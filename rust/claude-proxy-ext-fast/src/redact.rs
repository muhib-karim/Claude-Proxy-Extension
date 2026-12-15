//! Linear-time zero-backtracking secret & credential redactor using bulk slice copying
//! and O(1) first-byte dispatch. 100% parity with `redactSecretsJs` in `lib/proxy-ext-fast.js`.

#[inline]
fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+' | b'/' | b'=')
}

#[inline]
fn is_simple_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

#[inline]
fn is_auth_value_char(b: u8) -> bool {
    !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b',' | b';')
}

#[inline]
fn starts_with_ci(hay: &[u8], needle: &[u8]) -> bool {
    hay.len() >= needle.len() && hay[..needle.len()].eq_ignore_ascii_case(needle)
}

/// Fast URL credential redaction: only scans around `://` occurrences via `windows` / byte jump.
pub fn redact_url_credentials(text: &str) -> String {
    let b = text.as_bytes();
    if !b.contains(&b'@') {
        return text.to_string();
    }
    let mut out = String::with_capacity(b.len());
    let mut last = 0;
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] == b':' && b[i + 1] == b'/' && b[i + 2] == b'/' {
            // Walk back to verify valid scheme `[A-Za-z][A-Za-z0-9+.-]*`
            let mut s = i;
            while s > last
                && (b[s - 1].is_ascii_alphanumeric() || matches!(b[s - 1], b'+' | b'.' | b'-'))
            {
                s -= 1;
            }
            if s < i && b[s].is_ascii_alphabetic() {
                let auth_start = i + 3;
                let mut k = auth_start;
                let mut last_at = None;
                while k < b.len()
                    && !b[k].is_ascii_whitespace()
                    && !matches!(b[k], b'/' | b'?' | b'#' | b'"' | b'\'' | b'<' | b'>')
                {
                    if b[k] == b'@' {
                        last_at = Some(k);
                    }
                    k += 1;
                }
                if let Some(at_pos) = last_at {
                    if at_pos > auth_start {
                        out.push_str(&text[last..auth_start]);
                        out.push_str("***@");
                        out.push_str(&text[at_pos + 1..k]);
                        last = k;
                        i = k;
                        continue;
                    }
                }
                i = k;
                continue;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    if last == 0 {
        return text.to_string();
    }
    out.push_str(&text[last..]);
    out
}

/// Bulk-copying O(n) redactor with O(1) first-byte dispatch (skips >90% of bytes in 1 switch).
pub fn redact_secrets(text: &str) -> String {
    let stage1 = redact_url_credentials(text);
    let b = stage1.as_bytes();
    let mut out = String::with_capacity(b.len());
    let mut last = 0usize;
    let mut i = 0usize;

    while i < b.len() {
        match b[i] {
            b'B' | b'b' => {
                if (i == 0 || !b[i - 1].is_ascii_alphanumeric())
                    && (starts_with_ci(&b[i..], b"bearer ")
                        || starts_with_ci(&b[i..], b"bearer\t")
                        || starts_with_ci(&b[i..], b"basic ")
                        || starts_with_ci(&b[i..], b"basic\t"))
                {
                    let kw_len = if starts_with_ci(&b[i..], b"bearer") { 6 } else { 5 };
                    let mut j = i + kw_len;
                    while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                        j += 1;
                    }
                    let val_start = j;
                    while j < b.len() && is_auth_value_char(b[j]) {
                        j += 1;
                    }
                    if j > val_start {
                        out.push_str(&stage1[last..val_start]);
                        out.push_str("[REDACTED]");
                        last = j;
                        i = j;
                        continue;
                    }
                }
            }
            b'-' => {
                if starts_with_ci(&b[i..], b"--csrf_token") {
                    let mut j = i + 12;
                    let sep_start = j;
                    while j < b.len() && (b[j] == b'=' || b[j] == b' ' || b[j] == b'\t') {
                        j += 1;
                    }
                    if j > sep_start {
                        let val_start = j;
                        while j < b.len() && is_auth_value_char(b[j]) {
                            j += 1;
                        }
                        if j > val_start {
                            out.push_str(&stage1[last..val_start]);
                            out.push_str("[REDACTED]");
                            last = j;
                            i = j;
                            continue;
                        }
                    }
                }
            }
            b'X' | b'x' => {
                if starts_with_ci(&b[i..], b"x-codeium-csrf-token") {
                    let mut j = i + 20;
                    let sep_start = j;
                    while j < b.len() && matches!(b[j], b':' | b'=' | b' ' | b'\t') {
                        j += 1;
                    }
                    if j > sep_start {
                        let val_start = j;
                        while j < b.len() && is_auth_value_char(b[j]) {
                            j += 1;
                        }
                        if j > val_start {
                            out.push_str(&stage1[last..val_start]);
                            out.push_str("[REDACTED]");
                            last = j;
                            i = j;
                            continue;
                        }
                    }
                }
            }
            b'y' => {
                if b[i..].starts_with(b"ya29.") {
                    let mut j = i + 5;
                    while j < b.len() && is_token_char(b[j]) {
                        j += 1;
                    }
                    if j > i + 5 {
                        out.push_str(&stage1[last..i]);
                        out.push_str("[REDACTED]");
                        last = j;
                        i = j;
                        continue;
                    }
                }
            }
            b'1' => {
                if b[i..].starts_with(b"1//") {
                    let mut j = i + 3;
                    while j < b.len() && is_simple_token_char(b[j]) {
                        j += 1;
                    }
                    if j >= i + 11 {
                        out.push_str(&stage1[last..i]);
                        out.push_str("[REDACTED]");
                        last = j;
                        i = j;
                        continue;
                    }
                }
            }
            b'A' => {
                if b[i..].starts_with(b"AIza") {
                    let mut j = i + 4;
                    while j < b.len() && is_simple_token_char(b[j]) {
                        j += 1;
                    }
                    if j >= i + 39 {
                        out.push_str(&stage1[last..i]);
                        out.push_str("[REDACTED]");
                        last = j;
                        i = j;
                        continue;
                    }
                }
            }
            b's' => {
                if i + 3 <= b.len() && b[i + 1] == b'k' && b[i + 2] == b'-' {
                    let mut j = i + 3;
                    if b[j..].starts_with(b"ant-") {
                        j += 4;
                    }
                    let body_start = j;
                    while j < b.len() && is_simple_token_char(b[j]) {
                        j += 1;
                    }
                    if j - body_start >= 16 {
                        out.push_str(&stage1[last..i]);
                        out.push_str("[REDACTED]");
                        last = j;
                        i = j;
                        continue;
                    }
                }
            }
            b'p' => {
                if b[i..].starts_with(b"pplx-") {
                    let mut j = i + 5;
                    while j < b.len() && is_simple_token_char(b[j]) {
                        j += 1;
                    }
                    if j >= i + 21 {
                        out.push_str(&stage1[last..i]);
                        out.push_str("[REDACTED]");
                        last = j;
                        i = j;
                        continue;
                    }
                }
            }
            b'G' => {
                if b[i..].starts_with(b"GOCSPX-") {
                    let mut j = i + 7;
                    while j < b.len() && is_simple_token_char(b[j]) {
                        j += 1;
                    }
                    if j >= i + 23 {
                        out.push_str(&stage1[last..i]);
                        out.push_str("[REDACTED]");
                        last = j;
                        i = j;
                        continue;
                    }
                }
            }
            b'e' => {
                if b[i..].starts_with(b"eyJ") {
                    let mut j = i + 3;
                    while j < b.len() && is_simple_token_char(b[j]) {
                        j += 1;
                    }
                    if j >= i + 9 && j < b.len() && b[j] == b'.' && b[j + 1..].starts_with(b"eyJ") {
                        let p2 = j + 1;
                        j = p2 + 3;
                        while j < b.len() && is_simple_token_char(b[j]) {
                            j += 1;
                        }
                        if j >= p2 + 9 && j < b.len() && b[j] == b'.' {
                            let p3 = j + 1;
                            j = p3;
                            while j < b.len() && is_simple_token_char(b[j]) {
                                j += 1;
                            }
                            if j >= p3 + 6 {
                                out.push_str(&stage1[last..i]);
                                out.push_str("[REDACTED]");
                                last = j;
                                i = j;
                                continue;
                            }
                        }
                    }
                }
            }
            b'"' => {
                // Only inspect short quoted keys (<= 16 bytes)
                let limit = (i + 18).min(b.len());
                if let Some(end_q) = b[i + 1..limit].iter().position(|&c| c == b'"') {
                    let key = &b[i + 1..i + 1 + end_q];
                    let is_secret_key = matches!(key.len(), 6..=13)
                        && (key.eq_ignore_ascii_case(b"access_token")
                            || key.eq_ignore_ascii_case(b"accessToken")
                            || key.eq_ignore_ascii_case(b"refresh_token")
                            || key.eq_ignore_ascii_case(b"refreshToken")
                            || key.eq_ignore_ascii_case(b"api_key")
                            || key.eq_ignore_ascii_case(b"apiKey")
                            || key.eq_ignore_ascii_case(b"csrf_token")
                            || key.eq_ignore_ascii_case(b"csrfToken")
                            || key.eq_ignore_ascii_case(b"session_token")
                            || key.eq_ignore_ascii_case(b"sessionToken")
                            || key.eq_ignore_ascii_case(b"password")
                            || key.eq_ignore_ascii_case(b"secret"));
                    if is_secret_key {
                        let mut j = i + 2 + end_q;
                        while j < b.len() && b[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        if j < b.len() && b[j] == b':' {
                            j += 1;
                            while j < b.len() && b[j].is_ascii_whitespace() {
                                j += 1;
                            }
                            if j < b.len() && b[j] == b'"' {
                                let val_q = j;
                                let mut k = j + 1;
                                while k < b.len() && b[k] != b'"' {
                                    if b[k] == b'\\' && k + 1 < b.len() {
                                        k += 2;
                                    } else {
                                        k += 1;
                                    }
                                }
                                if k < b.len() && b[k] == b'"' {
                                    out.push_str(&stage1[last..val_q + 1]);
                                    out.push_str("[REDACTED]\"");
                                    last = k + 1;
                                    i = k + 1;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }

    if last == 0 {
        return stage1;
    }
    out.push_str(&stage1[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redacts_all_secret_classes() {
        assert_eq!(
            redact_secrets("POST http://alice:hunter2@localhost:8080/v1 Authorization: Bearer tok_12345"),
            "POST http://***@localhost:8080/v1 Authorization: Bearer [REDACTED]"
        );
        assert_eq!(
            redact_secrets("language_server.exe --csrf_token=abc-999 --port 0"),
            "language_server.exe --csrf_token=[REDACTED] --port 0"
        );
        assert_eq!(
            redact_secrets("X-Codeium-Csrf-Token: tok-xyz-123"),
            "X-Codeium-Csrf-Token: [REDACTED]"
        );
        assert_eq!(
            redact_secrets(r#"{"access_token":"a1","csrfToken":"c2","ok":"keep"}"#),
            r#"{"access_token":"[REDACTED]","csrfToken":"[REDACTED]","ok":"keep"}"#
        );
    }
}
