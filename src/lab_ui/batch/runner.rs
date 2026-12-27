//! The worker may claim exactly one approved position. Further requests are
//! dispatched from the visible queue only, after rereading durable progress.
use super::*;
use crate::i18n::{msg, tr};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

pub(super) struct Job {
    pub index: usize,
    pub started: Instant,
    pub stop: Arc<AtomicBool>,
    result: Receiver<(Result<String>, Result<Batch>)>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Allow the subprocess runner to reap a child during app shutdown.
        let _ = self.result.recv_timeout(Duration::from_millis(400));
    }
}

impl Queue {
    pub(super) fn pause(&mut self, abort: bool) {
        self.remaining.clear();
        if abort && let Some(job) = &self.job {
            job.stop.store(true, Ordering::Release);
        }
        self.clear_approval();
    }

    pub(super) fn approved_order(&self, agents: &[Agent]) -> Result<VecDeque<usize>> {
        ensure!(
            self.job.is_none()
                && !self.stale
                && self.approval.is_some()
                && (self.batch.plan["workflow"] != true || self.accept_tools),
            "{}",
            tr("请先核对输入、预算与执行环境。")
        );
        ensure!(
            self.batch.slots.iter().all(|s| s["status"] != "running"),
            "{}",
            tr("请先核对未结束的请求。")
        );
        let current = self.batch.approval(self.budget)?;
        ensure!(
            self.approval.as_ref() == Some(&current),
            "{}",
            tr("输入、执行端或请求上限已变化，请重新确认。")
        );
        let order = current.order().iter().copied().collect::<VecDeque<_>>();
        for &i in &order {
            let name = text(&self.batch.slots[i]["agent"]);
            ensure!(
                self.runners
                    .iter()
                    .any(|a| a.kind.name() == name && agents.contains(a)),
                "{}",
                msg!("未找到计划中的 {name}，请刷新队列并核对安装位置。", name)
            );
        }
        Ok(order)
    }

    pub(super) fn dispatch(
        &mut self,
        screen: &egui::Context,
        ctx: &Workspace,
        agents: &[Agent],
    ) -> Result<()> {
        ensure!(
            self.job.is_none() && !self.stale,
            "{}",
            tr("请先刷新执行进度。")
        );
        let Some(index) = self.remaining.pop_front() else {
            return Ok(());
        };
        let name = text(&self.batch.slots[index]["agent"]);
        ensure!(
            self.batch.slots[index]["status"] == "pending"
                && self
                    .runners
                    .iter()
                    .any(|a| a.kind.name() == name && agents.contains(a)),
            "{}",
            tr("待运行项目或执行环境已变化，已暂停。")
        );
        let batch = self.batch.clone();
        let data = ctx.data.to_owned();
        let skill = ctx.selected.to_owned();
        let skills = ctx
            .skills
            .iter()
            .filter(|s| s["slug"] == batch.plan["skill"])
            .cloned()
            .collect::<Vec<_>>();
        let runners = self.runners.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let token = stop.clone();
        let (send, result) = mpsc::channel();
        let screen = screen.clone();
        #[cfg(test)]
        let simulate = self.simulate;
        std::thread::Builder::new()
            .name("lab-slot".into())
            .spawn(move || {
                #[cfg(test)]
                let reply = if simulate {
                    batch.simulate(index, &token, tr("合成回答，不留存正文"))
                } else {
                    batch.run_one(index, &token)
                };
                #[cfg(not(test))]
                let reply = batch.run_one(index, &token);
                let latest = storage::prepare(&data, &skills, &skill, &batch.uid, &runners);
                let _ = send.send((reply, latest));
                drop(send);
                screen.request_repaint();
            })
            .context(tr("无法启动实验任务"))?;
        self.selected = index;
        self.decisions[index] = Decision::default();
        self.job = Some(Job {
            index,
            started: Instant::now(),
            stop,
            result,
        });
        Ok(())
    }

    pub(super) fn poll(
        &mut self,
        screen: &egui::Context,
        ctx: &Workspace,
        agents: &[Agent],
    ) -> Result<()> {
        let pass = screen.cumulative_pass_nr();
        if (self.job.is_some() || self.approval.is_some() || self.accept_tools)
            && (pass > self.last_pass.saturating_add(1)
                || self.runners.iter().any(|a| !agents.contains(a)))
        {
            self.pause(false);
        }
        self.last_pass = pass;
        let Some(job) = &self.job else { return Ok(()) };
        let (reply, latest) = match job.result.try_recv() {
            Err(TryRecvError::Empty) => {
                screen.request_repaint_after(Duration::from_millis(160));
                return Ok(());
            }
            Err(TryRecvError::Disconnected) => {
                self.job = None;
                self.stale = true;
                self.pause(false);
                anyhow::bail!("{}", tr("执行中断，请核对已占用的请求，避免重复计费。"))
            }
            Ok(value) => value,
        };
        let index = job.index;
        self.job = None;
        let received = reply.map(|answer| self.answers[index] = Some(answer));
        let changed = latest.as_ref().is_ok_and(|b| !self.batch.same_runners(b));
        if let Err(e) = self.refresh(latest) {
            self.pause(false);
            return Err(e);
        }
        if let Err(e) = received {
            self.pause(false);
            self.selected = index;
            return Err(e);
        }
        if changed {
            self.pause(false);
            anyhow::bail!("{}", tr("执行端已变化，后续请求已暂停。请刷新并重新确认。"));
        }
        if self.remaining.is_empty() {
            self.selected = self.first_open();
            self.notice = tr("本轮已结束。请核对回答，后续请求需重新确认。").into();
        } else {
            self.dispatch(screen, ctx, agents)?;
        }
        Ok(())
    }
}
