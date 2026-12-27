#[derive(Default, Debug, Clone)]
pub struct Reading {
    pub source: &'static str,
    pub pct: Option<u64>,
    pub paused: bool,
    pub name: String,
    pub cancelled: bool,
    pub error: bool,
    pub empty: bool,
    pub detail: String,
}

fn percent(text: &str) -> Option<u64> {
    let head = text.split_once(['%', '％'])?.0.trim_end();
    head.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok().filter(|&p| p <= 100)
}

impl Reading {
    pub fn parse(title: &str, labels: &[&str]) -> Self {
        let mut row = Self { source:"files", ..Default::default() };
        for raw in std::iter::once(&title).chain(labels) {
            let lower = raw.trim().to_lowercase();
            let s = lower.as_str();
            if s.is_empty() { continue; }
            if let Some((key, value)) = raw.split_once([':', '：']) {
                let label = key.trim().to_lowercase();
                let value = value.trim();
                if matches!(label.as_str(), "name" | "名称" | "文件名" | "名稱") {
                    row.name = value.to_string();
                    continue;
                }
                if matches!(label.as_str(), "剩余项目" | "剩餘項目" | "items remaining") {
                    row.empty = value.split_whitespace().next() == Some("0");
                    if row.empty { row.pct = Some(100); }
                }
                if matches!(label.as_str(), "剩余时间" | "剩餘時間" | "time remaining" | "speed" | "速度") && !value.is_empty() {
                    if !row.detail.is_empty() { row.detail.push_str(" · "); }
                    row.detail.push_str(value);
                    continue;
                }
            }
            if row.source == "files" {
                row.source = if s.contains("复制") || s.contains("複製") || s.contains("copying") { "copy" }
                    else if s.contains("删除") || s.contains("刪除") || s.contains("回收") || s.contains("deleting") || s.contains("recycl") { "delete" }
                    else if s.contains("移动") || s.contains("移動") || s.contains("moving") { "move" }
                    else { "files" };
            }
            if row.pct.is_none() { row.pct = percent(s); }
            row.paused |= s.contains("已暂停") || s.contains("已暫停") || s.contains("paused") || s.contains("正在暂停");
            row.cancelled |= s.contains("已取消") || s.contains("正在取消") || s.contains("canceling") || s.contains("cancelled") || s.contains("cancelling");
            row.error |= s.contains("错误") || s.contains("失败") || s.contains("error ") || s.contains("failed") || s.contains("拒绝访问");
        }
        row
    }
    pub fn confirmed(&self) -> bool {
        !self.paused && !self.cancelled && !self.error && (self.pct == Some(100) || self.empty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_copy_move_delete_pause_and_verify() {
        let op = Reading::parse("已完成 37%", &["正在将 3 个项目复制到 桌面", "名称: 设计图.pdf"]);
        assert_eq!((op.source, op.pct, op.name.as_str()), ("copy", Some(37), "设计图.pdf"));
        let paused = Reading::parse("Paused - 53% complete", &["Moving 8 items"]);
        assert!(paused.paused);
        assert_eq!(paused.source, "move");
        let delete = Reading::parse("正在删除 3 个项目", &["已完成 100%"]);
        assert_eq!(delete.source, "delete");
        assert!(delete.confirmed());
        assert!(!Reading::parse("正在复制", &["正在计算"]).confirmed());
    }
    #[test]
    fn a_disappearing_window_does_not_prove_success() {
        assert!(!Reading::parse("98% complete", &["Copying 9 items"]).confirmed());
        assert!(!Reading::parse("100% complete", &["已取消"]).confirmed());
        assert!(!Reading::parse("100% complete", &["Error copying file"]).confirmed());
        assert!(!Reading::parse("100% 已暂停", &[]).confirmed());
        assert!(!Reading::parse("正在移动", &["速度: 100 MB/s"]).confirmed());
        assert!(Reading::parse("正在移动", &["剩余项目: 0 (0 字节)"]).confirmed());
    }
}
