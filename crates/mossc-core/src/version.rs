//! 版本号语义比较（自然排序 + 轻量预发布语义）。
//!
//! 用于模组版本列（本地版本 vs N 网最新版本）、更新检查与游戏版本约束判断。
//! - 忽略前导 `v`/`V`、分隔符（`.` `_` `-` 空格等）与 `+` 之后的构建元数据；
//! - 连续数字按数值比较（`1.10` > `1.9`），尾部多余的数字 `0` 视为等价（`1.2.0` == `1.2`）；
//! - `-beta` / `-rc1` 一类字母后缀按预发布处理，低于同版本正式版（`1.0-rc1` < `1.0`）；
//! - 双方都至少包含一个数字段时才给出比较结果，否则返回 `None` 交给调用方回退。

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// 已去掉前导零的数字段（"0" 表示零）。
    Num(String),
    /// 小写字母段。
    Text(String),
}

fn push_token(cur: &mut String, digit: bool, out: &mut Vec<Token>) {
    if cur.is_empty() {
        return;
    }
    if digit {
        let trimmed = cur.trim_start_matches('0');
        out.push(Token::Num(if trimmed.is_empty() {
            "0".to_owned()
        } else {
            trimmed.to_owned()
        }));
    } else {
        out.push(Token::Text(cur.to_ascii_lowercase()));
    }
    cur.clear();
}

fn tokenize(raw: &str) -> Vec<Token> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split('+').next().unwrap_or(trimmed);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_digit = false;
    for ch in core.chars() {
        if ch.is_ascii_alphanumeric() {
            let digit = ch.is_ascii_digit();
            if !cur.is_empty() && digit != cur_digit {
                push_token(&mut cur, cur_digit, &mut out);
            }
            cur.push(ch);
            cur_digit = digit;
        } else {
            push_token(&mut cur, cur_digit, &mut out);
        }
    }
    push_token(&mut cur, cur_digit, &mut out);
    out
}

fn cmp_num(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn cmp_token(a: &Token, b: &Token) -> Ordering {
    match (a, b) {
        (Token::Num(x), Token::Num(y)) => cmp_num(x, y),
        (Token::Text(x), Token::Text(y)) => x.cmp(y),
        // 同位置出现数字段与字母段时，数字段视为更大的正式版本。
        (Token::Num(_), Token::Text(_)) => Ordering::Greater,
        (Token::Text(_), Token::Num(_)) => Ordering::Less,
    }
}

/// 比较两个版本号字符串；任一方没有任何数字段时返回 `None`。
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let ta = tokenize(a);
    let tb = tokenize(b);
    let has_num = |tokens: &[Token]| tokens.iter().any(|t| matches!(t, Token::Num(_)));
    if !has_num(&ta) || !has_num(&tb) {
        return None;
    }
    let len = ta.len().max(tb.len());
    for i in 0..len {
        match (ta.get(i), tb.get(i)) {
            (Some(x), Some(y)) => {
                let ord = cmp_token(x, y);
                if ord != Ordering::Equal {
                    return Some(ord);
                }
            }
            (Some(Token::Num(n)), None) => {
                if n != "0" {
                    return Some(Ordering::Greater);
                }
            }
            (Some(Token::Text(_)), None) => return Some(Ordering::Less),
            (None, Some(Token::Num(n))) => {
                if n != "0" {
                    return Some(Ordering::Less);
                }
            }
            (None, Some(Token::Text(_))) => return Some(Ordering::Greater),
            (None, None) => break,
        }
    }
    Some(Ordering::Equal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_segments_compare_naturally() {
        assert_eq!(compare_versions("1.10", "1.9"), Some(Ordering::Greater));
        assert_eq!(compare_versions("1.2.10", "1.2.9"), Some(Ordering::Greater));
        assert_eq!(compare_versions("1.2.0", "1.2"), Some(Ordering::Equal));
        assert_eq!(compare_versions("v1.2.0", "1.2"), Some(Ordering::Equal));
        assert_eq!(compare_versions("2.0", "2.0.0.0"), Some(Ordering::Equal));
        assert_eq!(compare_versions("1.0", "2.0"), Some(Ordering::Less));
        assert_eq!(compare_versions("1.6.1170", "1.6.640"), Some(Ordering::Greater));
    }

    #[test]
    fn prerelease_suffixes_sort_below_release() {
        assert_eq!(compare_versions("1.0-beta", "1.0"), Some(Ordering::Less));
        assert_eq!(compare_versions("2.0.0-rc1", "2.0.0"), Some(Ordering::Less));
        assert_eq!(compare_versions("1.0-rc2", "1.0-rc1"), Some(Ordering::Greater));
        assert_eq!(compare_versions("1.0.1", "1.0-beta"), Some(Ordering::Greater));
        assert_eq!(compare_versions("3.0+build.5", "3.0"), Some(Ordering::Equal));
    }

    #[test]
    fn invalid_versions_return_none() {
        assert_eq!(compare_versions("1.0", "abc"), None);
        assert_eq!(compare_versions("", "1.0"), None);
        assert_eq!(compare_versions("beta", "alpha"), None);
    }
}
