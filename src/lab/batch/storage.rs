use super::*;

pub(super) struct Archive {
    pub data: PathBuf,
    pub id: String,
    pub uid: String,
    pub plan_hash: String,
    pub spec: Vec<V>,
    pub receipts: Vec<V>,
    pub selected: Vec<V>,
}

/// Hold a process lock across the external call, but never a SQLite writer
/// lock. After a crash only an explicit user decision can clear "running".
pub(super) struct Lease(fs::File);
impl Lease {
    pub fn take(data: &Path) -> Result<Self> {
        let path = data.join("lab-run.lock");
        ensure!(
            data.canonicalize()? == data && !catalog::linked_if_present(&path)?,
            "实验锁位置已变化"
        );
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        file.try_lock()
            .context("另一次实验仍在执行，请等待或先停止")?;
        Ok(Self(file))
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(super) fn open(data: &Path, read_only: bool) -> Result<Connection> {
    ensure!(data.canonicalize()? == data, "实验库位置已变化，请重新打开");
    database::existing(
        data,
        if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        },
        Duration::from_secs(5),
    )?
    .context("实验库位置已变化，请重新打开")
}

pub(super) fn read_plan(db: &Connection, id: &str, uid: &str) -> Result<V> {
    let raw: String = db
        .query_row(
            "SELECT value FROM lab WHERE uid=? AND skill=? AND kind='plan' AND trials IS NULL",
            params![uid, id],
            |r| r.get(0),
        )
        .context("计划已完成或不存在，请重新打开实验列表")?;
    database::record(&raw, uid, "plan")
}

impl Archive {
    pub fn check_plan(&self, db: &Connection) -> Result<()> {
        ensure!(
            digest(&read_plan(db, &self.id, &self.uid)?) == self.plan_hash,
            "冻结计划已变化，请重新核对"
        );
        Ok(())
    }
    pub fn pending(&self, index: usize) -> V {
        let mut row = self.spec[index].clone();
        row["status"] = json!("pending");
        row["planHash"] = json!(self.plan_hash);
        row["previewHash"] = self.receipts[index]["sha256"].clone();
        row["origin"] = json!("local");
        row["sent"] = json!(false);
        for k in [
            "isolated",
            "injected",
            "loaded",
            "input",
            "outcome",
            "elapsedMs",
            "started",
            "modelActual",
            "cliVersion",
            "configDigest",
            "environmentId",
            "skillSet",
            "tokens",
            "costUsd",
        ] {
            row[k] = V::Null;
        }
        row
    }
    pub fn matches(&self, index: usize, row: &V) -> bool {
        row["planHash"] == self.plan_hash
            && row["origin"] == "local"
            && matches_slot(&self.spec[index], row)
            && row["previewHash"] == self.receipts[index]["sha256"]
            && if row["sent"] == false {
                row["input"].is_null()
            } else {
                row["input"] == self.receipts[index] && row["inputHash"] == row["previewHash"]
            }
    }
    pub fn get(&self, db: &Connection, index: usize) -> Result<Option<V>> {
        let raw: Option<String> = db
            .query_row(
                "SELECT record FROM lab_batch WHERE uid=? AND idx=?",
                params![self.uid, index],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.as_deref().map(serde_json::from_str).transpose()?)
    }
    pub fn restore(&self, db: &Connection) -> Result<Vec<V>> {
        let mut out = (0..self.spec.len())
            .map(|i| self.pending(i))
            .collect::<Vec<_>>();
        let mut q = db.prepare("SELECT idx,status,record FROM lab_batch WHERE uid=?")?;
        let mut rows = q.query([&self.uid])?;
        while let Some(r) = rows.next()? {
            let index = r.get::<_, usize>(0)?;
            let row: V = serde_json::from_str(&r.get::<_, String>(2)?)?;
            ensure!(
                index < out.len()
                    && row["status"] == r.get::<_, String>(1)?
                    && self.matches(index, &row),
                "已保存位置或输入摘要与计划不符，已停止，不能重发"
            );
            out[index] = row;
        }
        Ok(out)
    }
    pub fn claim(
        &self,
        db: &mut Connection,
        index: usize,
        identity: &str,
        stop: &AtomicBool,
    ) -> Result<V> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.check_plan(&tx)?;
        let running: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM lab_batch WHERE uid=? AND status='running')",
            [&self.uid],
            |r| r.get(0),
        )?;
        ensure!(
            !running,
            "有执行结果不明的位置，请先核对并明确标为缺测，不会自动重发"
        );
        ensure!(
            self.get(&tx, index)?.is_none(),
            "此位置已处理，不会重复发送"
        );
        let mut row = self.pending(index);
        let prior: Option<String> = tx
            .query_row(
                "SELECT json_extract(record,'$.cliIdentity') FROM lab_batch
             WHERE uid=? AND json_extract(record,'$.agent')=?
             AND json_extract(record,'$.cliIdentity') IS NOT NULL LIMIT 1",
                params![self.uid, value(&row["agent"])],
                |r| r.get(0),
            )
            .optional()?;
        ensure!(
            prior.is_none_or(|id| id == identity),
            "同一计划内 CLI 身份已变化，请另建计划"
        );
        row["cliIdentity"] = json!(identity);
        row["status"] = json!("running");
        row["started"] = json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.);
        row["sent"] = V::Null;
        row["input"] = self.receipts[index].clone();
        row["inputHash"] = row["previewHash"].clone();
        row["injected"] = json!(row["mode"] != "off");
        row["isolated"] = json!(row["workflow"] != true);
        if row["workflow"] != true {
            row["skillSet"] = if row["mode"] == "off" {
                json!("no-instructions")
            } else {
                json!(format!("text:{}", value(&row["version"])))
            };
        }
        ensure!(!stop.load(Ordering::Acquire), "实验已停止，尚未发送");
        tx.execute(
            "INSERT INTO lab_batch VALUES(?,?,'running',?)",
            params![self.uid, index, row.to_string()],
        )?;
        tx.commit()?;
        Ok(row)
    }
    pub fn record(
        &self,
        db: &mut Connection,
        index: usize,
        row: &V,
        old: Option<&str>,
    ) -> Result<()> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.check_plan(&tx)?;
        ensure!(self.matches(index, row), "验收结果与执行位置或输入不符");
        let n = if let Some(old) = old {
            tx.execute(
                "UPDATE lab_batch SET status=?,record=? WHERE uid=? AND idx=? AND status=?",
                params![value(&row["status"]), row.to_string(), self.uid, index, old],
            )?
        } else {
            tx.execute(
                "INSERT OR IGNORE INTO lab_batch VALUES(?,?,?,?)",
                params![self.uid, index, value(&row["status"]), row.to_string()],
            )?
        };
        ensure!(n == 1, "此位置已变化，请刷新后再核对");
        tx.commit()?;
        Ok(())
    }
}
