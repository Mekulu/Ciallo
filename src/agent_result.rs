pub(crate) fn summarize_reply(message: &str) -> String {
    let mut summary = String::new();
    let mut in_code = false;
    let mut after_heading = false;
    for line in message.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            in_code = !in_code;
            continue;
        }
        if in_code || line.starts_with('|') { continue; }

        let heading = line.starts_with('#');
        let line = line.trim_start_matches(['#', '>', '-', '*', ' ']).trim();
        if line.is_empty() { continue; }

        if after_heading {
            summary.push_str(if summary.is_ascii() { ": " } else { "：" });
        } else if !summary.is_empty() {
            summary.push(' ');
        }
        let line = inline_text(&line.replace("**", "").replace('`', ""));
        let ends_sentence = line.ends_with(['。', '！', '？', '.', '!', '?']);
        after_heading = heading && !ends_sentence && !line.ends_with([':', '：']);
        summary.push_str(&line);
        let len = summary.chars().count();
        if len >= 40 || ends_sentence && len >= 12 {
            break;
        }
    }
    let mut chars = summary.chars();
    let mut clipped: String = chars.by_ref().take(140).collect();
    if chars.next().is_some() {
        clipped.truncate(clipped.trim_end().len());
        clipped.push('…');
    }
    clipped
}

fn inline_text(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((prefix, after)) = rest.split_once('[') {
        let Some((label, url)) = after.split_once("](") else { break; };
        let Some((_, tail)) = url.split_once(')') else { break; };
        if label.contains(['[', ']']) {
            out.push_str(prefix);
            out.push('[');
            rest = after;
            continue;
        }
        out.push_str(prefix);
        out.push_str(label);
        rest = tail;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::summarize_reply;

    #[test]
    fn notification_extracts_readable_reply_without_code_or_link_targets() {
        assert_eq!(
            summarize_reply("## 改好了\n\n改了 **[岛.rs](C:/work/岛.rs)**，测试通过。\n```\n隐藏的命令\n```"),
            "改好了：改了 岛.rs，测试通过。"
        );
        assert!(summarize_reply("```sh\nsecret\n```").is_empty());
    }
}
pub(crate) fn notification_reply(message: &str) -> String {
    let mut in_code = false;
    let mut lines = Vec::new();
    for line in message.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            in_code = !in_code;
        } else if !in_code && !line.starts_with('|') {
            lines.push(inline_text(line.trim_start_matches('#').trim_start()));
        }
    }
    lines.join("\n").trim().to_owned()
}

pub(crate) fn failure_reply(headline: &str, description: &str) -> String {
    let mut headline = notification_reply(headline);
    if headline.is_empty() { headline.push_str("任务执行中断"); }
    let description = notification_reply(description);
    if !description.is_empty() && !headline.contains(&description) {
        headline.push_str("\n\n");
        headline.push_str(&description);
    }
    headline
}

