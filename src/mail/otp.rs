// Verification codes are selected by their surrounding words, not just their
// length. Pure text logic: MIME decoding belongs to the existing mail reader.
const STRONG: &[&str] = &[
    "验证码", "驗證碼", "校验码", "校驗碼", "认证码", "認證碼", "动态密码", "動態密碼",
    "一次性密码", "一次性密碼", "登录码", "登入码", "verification code", "security code",
    "authentication code", "one-time password", "one time password", "one-time code",
    "one time code", "login code", "sign-in code", "your code", "code is", "code:", "otp",
];
const OTHER: &[&str] = &[
    "订单", "訂單", "order", "发票", "invoice", "金额", "amount", "合计", "total",
    "优惠", "優惠", "coupon", "promo", "discount", "邮编", "postal", "zip code",
    "电话", "phone", "tracking", "运单", "物流",
];

fn normalized(text: &str) -> String {
    text.chars().map(|c| match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap(),
        '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{3000}' => ' ',
        _ => c,
    }).collect()
}

fn distance(start: usize, end: usize, at: usize, len: usize) -> usize {
    if at + len <= start { start - at - len } else { at.saturating_sub(end) }
}

fn nearest(text: &str, start: usize, end: usize, words: &[&str]) -> Option<usize> {
    words.iter().flat_map(|word| text.match_indices(word).map(move |(at, _)| distance(start, end, at, word.len())))
        .min()
}

fn looks_like_date(code: &str) -> bool {
    if code.len() != 8 || !code.bytes().all(|b| b.is_ascii_digit()) { return false; }
    let year = code[..4].parse::<u32>().unwrap_or(0);
    let month = code[4..6].parse::<u32>().unwrap_or(0);
    let day = code[6..].parse::<u32>().unwrap_or(0);
    (1900..=2100).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day)
}

pub fn extract(subject: &str, body: &str) -> Option<String> {
    let subject = normalized(subject);
    let body = normalized(body);
    // Bound work on huge letters; codes normally precede footers and quoted mail.
    let body: String = body.chars().take(30_000).collect();
    let text = format!("{subject}\n{body}");
    // ASCII-only lowercasing preserves byte offsets for Chinese and Unicode whitespace.
    let lower = text.to_ascii_lowercase();
    let subject_has_hint = STRONG.iter().any(|word| subject.to_ascii_lowercase().contains(word));
    let mut best: Option<(i32, String)> = None;
    let mut start = None;
    let mut tokens = Vec::new();
    for (at, c) in text.char_indices().chain(std::iter::once((text.len(), '\0'))) {
        if c.is_ascii_alphanumeric() || c == '-' {
            start.get_or_insert(at);
        } else if let Some(from) = start.take() {
            tokens.push((from, at));
        }
    }
    for (start, end) in tokens {
        let code = &text[start..end];
        if !(4..=10).contains(&code.len()) || !code.bytes().all(|b| b.is_ascii_alphanumeric())
            || !code.bytes().any(|b| b.is_ascii_digit()) || looks_like_date(code) { continue; }
        let before = &lower[..start];
        let after = &lower[end..];
        // Numeric fragments in times, dotted addresses, money and longer IDs are not codes.
        if before.ends_with(['/', '@'])
            || before.ends_with([':', '.']) && before.chars().rev().nth(1).is_some_and(|c| c.is_ascii_digit())
            || after.starts_with([':', '/', '@'])
            || before.ends_with(['$', '¥', '￥']) { continue; }
        let hint = nearest(&lower, start, end, STRONG);
        let Some(gap) = hint.filter(|gap| *gap <= 72) else { continue; };
        let mut score = 110 - gap as i32;
        if nearest(&lower, start, end, &["promo code", "discount code", "coupon code", "优惠码", "優惠碼"])
            .is_some_and(|distance| distance <= 32) { score -= 85; }
        if start < subject.len() { score += 12; }
        if subject_has_hint { score += 5; }
        if code.len() > 8 && code.bytes().all(|b| b.is_ascii_digit()) { score -= 25; }
        if let Some(other) = nearest(&lower, start, end, OTHER).filter(|d| *d <= 24) {
            // A nearer explicit order/price/promotion label beats a distant code hint.
            if other <= gap { score -= 85; }
        }
        if score >= 65 && best.as_ref().is_none_or(|(old, _)| score > *old) {
            best = Some((score, code.to_string()));
        }
    }
    best.map(|(_, code)| code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_chinese_english_and_mixed_codes_without_losing_zeroes() {
        for (subject, body, expected) in [
            ("登录验证码", "您的验证码为 012345，五分钟内有效", "012345"),
            ("Sign in", "Your verification code is A7b9C2. It expires in 10 minutes.", "A7b9C2"),
            ("安全验证", "验证码：\u{202F}００１２３４", "001234"),
            ("Your code is 947201", "Please use it to sign in.", "947201"),
            ("Authentication", "OTP: 123456", "123456"),
        ] {
            assert_eq!(extract(subject, body).as_deref(), Some(expected), "{subject}: {body}");
        }
    }

    #[test]
    fn nearby_code_label_wins_over_order_amount_and_date() {
        assert_eq!(extract("订单确认", "订单号 875421。您的验证码：012345。金额 ￥1580。"), Some("012345".into()));
        assert_eq!(extract("Security code", "Date: 20261105. Your verification code is 476291."), Some("476291".into()));
        assert_eq!(extract("Security code", "Order: 1234567890. Verification code: 546781."), Some("546781".into()));
    }

    #[test]
    fn ordinary_numbers_promotions_and_partial_identifiers_are_not_codes() {
        for (subject, body) in [
            ("Invoice 123456", "Total: 456789"),
            ("优惠通知", "Your promo code: SAVE2026"),
            ("Verification code", "Your order number is 1234567890"),
            ("Security code", "Generated on 2026-11-05 at 12:3456"),
            ("Hello", "Please call 12345678"),
            ("Security code", "See https://example.test/123456"),
        ] {
            assert_eq!(extract(subject, body), None, "{subject}: {body}");
        }
    }

    #[test]
    fn codes_are_not_inferred_from_distant_quoted_context() {
        assert_eq!(extract("Verification code", &format!("{}\nOrder: 567890", "text ".repeat(40))), None);
    }
}
