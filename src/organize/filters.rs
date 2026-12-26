//! A saved view contains only library search predicates, never scan settings.
use super::*;
use crate::catalog::redact;

pub const STATUSES: &[&str] = &[
    "已收藏",
    "未分类",
    "多份来源",
    "同内容多处安装",
    "同名异版",
    "共享链接",
    "草稿",
    "有会话记录",
    "未见会话",
    "跨端有记录",
    "有失败回执",
    "位置异常",
    "有分类建议",
];

fn filter(value: &V) -> Result<V> {
    let mut out = json!({"query":"","agent":"","scope":"","status":"","category":null,"tags":[],"personal":false,"mode":0,"sort":0});
    for (k, v) in value.as_object().context("筛选内容格式无效")? {
        let valid = match k.as_str() {
            "query" | "agent" | "scope" => v.as_str().is_some_and(|s| {
                s.chars().count() <= 512 && !s.chars().any(char::is_control) && redact(s) == s
            }),
            "status" => v
                .as_str()
                .is_some_and(|s| s.is_empty() || s == "已归档" || STATUSES.contains(&s)),
            "category" => v.is_null() || v.is_string(),
            "tags" => {
                out["tags"] = json!(normalize_tags(v)?);
                continue;
            }
            "personal" => v.is_boolean(),
            "mode" => matches!(v.as_u64(), Some(0 | 2 | 3)),
            "sort" => matches!(v.as_u64(), Some(0..=3)),
            _ => false,
        };
        ensure!(valid, "筛选条件无效或包含敏感内容");
        out[k] = v.clone();
    }
    Ok(out)
}
fn name_for(rows: &[V], id: &str, name: &str) -> Result<String> {
    let name = name.trim();
    ensure!(
        !name.is_empty()
            && name.chars().count() <= 32
            && !name.chars().any(char::is_control)
            && redact(name) == name,
        "请输入 1 至 32 个字符的筛选名称，避免包含敏感信息"
    );
    let normalized = name.to_lowercase();
    ensure!(
        !rows
            .iter()
            .any(|r| r["id"] != id && text(&r["name"]).to_lowercase() == normalized),
        "已有同名筛选"
    );
    Ok(name.to_owned())
}
fn load(db: &Connection) -> Result<Vec<V>> {
    let mut rows: Vec<V> = serde_json::from_value(meta(db, "library_filters", json!([]))?)?;
    for row in &mut rows {
        ensure!(
            row["id"].is_string() && row["name"].is_string() && row["rev"].is_u64(),
            "常用筛选记录损坏"
        );
        row["filter"] = filter(&row["filter"])?;
    }
    Ok(rows)
}
impl Store {
    pub fn saved_filters(&self) -> Result<Vec<V>> {
        load(&self.db()?)
    }
    fn edit_filters<T>(
        &self,
        edit: impl FnOnce(&Connection, &mut Vec<V>) -> Result<T>,
    ) -> Result<T> {
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut rows = load(&tx)?;
        let result = edit(&tx, &mut rows)?;
        write_meta(&tx, "library_filters", &V::Array(rows))?;
        tx.commit()?;
        Ok(result)
    }
    pub fn save_filter(&self, name: &str, value: &V) -> Result<V> {
        let view = filter(value)?;
        self.edit_filters(|tx, rows| {
            let name = name_for(rows, "", name)?;
            if let Some(id) = view["category"].as_str().filter(|s| !s.is_empty()) {
                ensure!(
                    Labels::read(tx)?.names.contains_key(id),
                    "分类已变更，请重新选择"
                );
            }
            let id: String = tx.query_row("SELECT lower(hex(randomblob(16)))", [], |r| r.get(0))?;
            let row = json!({"id":id,"name":name,"rev":1,"filter":view});
            rows.push(row.clone());
            Ok(row)
        })
    }
    pub fn rename_filter(&self, id: &str, rev: u64, name: &str) -> Result<()> {
        self.edit_filters(|_, rows| {
            let name = name_for(rows, id, name)?;
            let row = rows
                .iter_mut()
                .find(|r| r["id"] == id && r["rev"] == rev)
                .context("筛选已变更，请重新打开")?;
            row["name"] = json!(name);
            row["rev"] = json!(rev.checked_add(1).context("筛选版本无效")?);
            Ok(())
        })
    }
    pub fn delete_filter(&self, id: &str, rev: u64) -> Result<()> {
        self.edit_filters(|_, rows| {
            let i = rows
                .iter()
                .position(|r| r["id"] == id && r["rev"] == rev)
                .context("筛选已变更，请重新打开")?;
            rows.remove(i);
            Ok(())
        })
    }
}
