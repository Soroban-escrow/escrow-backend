//! The `/bounty` comment commands. Parsed from the FIRST non-blank line outside
//! fenced code blocks, block quotes, inline code, and HTML comments.

use crate::amounts::{TOKEN_DECIMALS, from_base_units, to_base_units_with};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenSymbol {
    Usdc,
    Xlm,
}

impl TokenSymbol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usdc => "USDC",
            Self::Xlm => "XLM",
        }
    }

    pub fn decimals(self) -> u32 {
        TOKEN_DECIMALS
    }

    pub fn min_base_units(self) -> i128 {
        10_000 // 0.001 token
    }

    pub fn max_base_units(self) -> i128 {
        10_000_000_000_000 // 1,000,000 tokens
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Fund { amount: i128, token: TokenSymbol, days: u32 },
    Topup { amount: i128 },
    Dispute { reason: String },
    Review,
    Help,
    Error(String),
}

pub const DEFAULT_DAYS: u32 = 14;
pub const MIN_DAYS: u32 = 1;
pub const MAX_DAYS: u32 = 365;
pub const USAGE: &str = "Usage: /bounty <amount> [USDC|XLM] [<days>d|<weeks>w] | /bounty topup <amount> | /bounty dispute <reason> | /bounty review | /bounty help";

fn normalize_thousands(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.starts_with('-') {
        return Err("Amount must be greater than zero, e.g. /bounty 50 USDC 14d.".into());
    }
    if !s.contains(',') {
        return Ok(s.to_string());
    }
    let (int_part, frac_part) = match s.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (s, None),
    };
    if frac_part.is_some_and(|f| f.contains(',')) {
        return Err(format!(
            "Ambiguous comma in \"{s}\". Use '.' for decimals and ',' only for 3-digit thousands groups, e.g. /bounty 1,000.50 USDC."
        ));
    }
    let groups: Vec<&str> = int_part.split(',').collect();
    let valid_groups = groups.len() > 1
        && (1..=3).contains(&groups[0].len())
        && groups[0].bytes().all(|b| b.is_ascii_digit())
        && groups[1..].iter().all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()));
    if !valid_groups {
        return Err(format!("Ambiguous amount \"{s}\". Use '.' for decimals (e.g. 1.5) and ',' only for 3-digit thousands (e.g. 1,000)."));
    }
    let joined = groups.concat();
    Ok(match frac_part {
        Some(f) => format!("{joined}.{f}"),
        None => joined,
    })
}

fn parse_amount_for(raw: &str, token: TokenSymbol) -> Result<i128, String> {
    let normalized = normalize_thousands(raw)?;
    let amount = match to_base_units_with(&normalized, token.decimals()) {
        Ok(v) => v,
        Err(crate::amounts::AmountError::TooManyDecimals(_)) => {
            return Err(format!(
                "Too many decimal places in \"{raw}\". {} supports up to {} decimals, e.g. /bounty 50.25 {}.",
                token.as_str(),
                token.decimals(),
                token.as_str()
            ));
        }
        Err(_) => {
            return Err(format!("Invalid amount \"{raw}\". Example: /bounty 50 {} 14d.", token.as_str()));
        }
    };
    if amount <= 0 {
        return Err(format!("Amount must be greater than zero, e.g. /bounty 50 {} 14d.", token.as_str()));
    }
    if amount < token.min_base_units() || amount > token.max_base_units() {
        return Err(format!(
            "Amount out of range for {}: must be between {} and {} {}, e.g. /bounty 50 {}.",
            token.as_str(),
            from_base_units(token.min_base_units(), token.decimals(), 0),
            from_base_units(token.max_base_units(), token.decimals(), 0),
            token.as_str(),
            token.as_str()
        ));
    }
    Ok(amount)
}

fn split_amount_and_token(raw: &str) -> (&str, Option<&str>) {
    let trimmed = raw.trim();
    let idx = trimmed.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',' && c != '-' && c != '+');
    match idx {
        Some(i) if i > 0 => (&trimmed[..i], Some(&trimmed[i..])),
        _ => (trimmed, None),
    }
}

fn parse_token_symbol(raw: &str) -> Option<TokenSymbol> {
    match raw.to_ascii_uppercase().as_str() {
        "USDC" => Some(TokenSymbol::Usdc),
        "XLM" => Some(TokenSymbol::Xlm),
        _ => None,
    }
}

fn parse_duration_token(raw: &str) -> Option<Result<u32, String>> {
    let lower = raw.to_ascii_lowercase();
    if let Some(num_str) = lower.strip_suffix("days").or_else(|| lower.strip_suffix("day")).or_else(|| lower.strip_suffix('d')) {
        if !num_str.is_empty() && num_str.bytes().all(|b| b.is_ascii_digit()) {
            return Some(
                num_str.parse::<u32>().map_err(|_| format!("Invalid duration \"{raw}\". Allowed range: {MIN_DAYS}d..={MAX_DAYS}d.")),
            );
        }
    }
    if let Some(num_str) = lower.strip_suffix("weeks").or_else(|| lower.strip_suffix("week")).or_else(|| lower.strip_suffix('w')) {
        if !num_str.is_empty() && num_str.bytes().all(|b| b.is_ascii_digit()) {
            return Some(
                num_str
                    .parse::<u32>()
                    .ok()
                    .and_then(|w| w.checked_mul(7))
                    .ok_or_else(|| format!("Invalid duration \"{raw}\". Allowed range: {MIN_DAYS}d..={MAX_DAYS}d.")),
            );
        }
    }
    None
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        dp[i][0] = i;
    }
    for j in 0..=b.len() {
        dp[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            dp[i][j] = (dp[i - 1][j] + 1).min(dp[i][j - 1] + 1).min(dp[i - 1][j - 1] + cost);
        }
    }
    dp[a.len()][b.len()]
}

fn suggest_subcommand(word: &str) -> Option<&'static str> {
    let lower = word.to_ascii_lowercase();
    ["help", "dispute", "review", "topup"]
        .into_iter()
        .map(|cand| (cand, edit_distance(&lower, cand)))
        .filter(|(_, d)| *d <= 2)
        .min_by_key(|(_, d)| *d)
        .map(|(cand, _)| cand)
}

/// Extract the first non-blank line outside fenced code blocks, HTML comments,
/// block quotes, and inline code spans.
fn first_command_line(body: &str) -> Option<&str> {
    let mut in_fence: Option<&str> = None;
    let mut in_html_comment = false;

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(fence) = in_fence {
            if trimmed.starts_with(fence) {
                in_fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") {
            in_fence = Some("```");
            continue;
        }
        if trimmed.starts_with("~~~") {
            in_fence = Some("~~~");
            continue;
        }
        if in_html_comment {
            if trimmed.contains("-->") {
                in_html_comment = false;
            }
            continue;
        }
        if trimmed.starts_with("<!--") {
            if !trimmed.contains("-->") {
                in_html_comment = true;
            }
            continue;
        }
        if trimmed.starts_with('>') || trimmed.starts_with('`') {
            return None;
        }
        return Some(trimmed);
    }
    None
}

/// Returns `None` if the comment is not a `/bounty` command at all.
pub fn parse_command(body: &str) -> Option<Command> {
    let first = first_command_line(body)?;
    let parts: Vec<&str> = first.split_whitespace().collect();
    if !parts.first()?.eq_ignore_ascii_case("/bounty") {
        return None;
    }

    let rest = &parts[1..];
    if rest.is_empty() {
        return Some(Command::Help);
    }

    let head = rest[0].to_ascii_lowercase();
    if head == "help" {
        return Some(Command::Help);
    }
    if head == "review" {
        return Some(Command::Review);
    }
    if head == "dispute" {
        let reason = rest[1..].join(" ");
        let reason = reason.trim();
        return Some(if reason.is_empty() {
            Command::Error("Please give a reason, e.g. /bounty dispute PR does not meet acceptance criteria.".into())
        } else {
            Command::Dispute { reason: reason.to_string() }
        });
    }
    if head == "topup" {
        let Some(raw) = rest.get(1) else {
            return Some(Command::Error(format!("Please give an amount, e.g. /bounty topup 25. {USAGE}")));
        };
        return Some(match parse_amount_for(raw, TokenSymbol::Usdc) {
            Ok(amount) => Command::Topup { amount },
            Err(m) => Command::Error(m),
        });
    }

    let (amt_str, attached_token) = split_amount_and_token(rest[0]);
    let looks_numeric = amt_str.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '-' || c == '+' || c == '.');

    if !looks_numeric {
        if let Some(suggestion) = suggest_subcommand(rest[0]) {
            return Some(Command::Error(format!("Unknown subcommand \"{}\". Did you mean `/bounty {suggestion}`? {USAGE}", rest[0])));
        }
        return Some(Command::Error(format!("Invalid amount \"{}\". Example: /bounty 50 USDC 14d.", rest[0])));
    }

    let mut token = TokenSymbol::Usdc;
    if let Some(tok_str) = attached_token {
        match parse_token_symbol(tok_str) {
            Some(sym) => token = sym,
            None => {
                return Some(Command::Error(format!("Unsupported token \"{tok_str}\". Use USDC or XLM, e.g. /bounty 50 USDC 14d.")));
            }
        }
    }

    let mut days = DEFAULT_DAYS;
    let mut i = 1;
    while i < rest.len() {
        let p = rest[i];
        if let Some(sym) = parse_token_symbol(p) {
            token = sym;
            i += 1;
            continue;
        }
        if let Some(dur_res) = parse_duration_token(p) {
            match dur_res {
                Ok(d) => days = d,
                Err(m) => return Some(Command::Error(m)),
            }
            i += 1;
            continue;
        }
        // Handle `<n> days` / `<n> weeks` separated by whitespace
        if p.bytes().all(|b| b.is_ascii_digit()) && i + 1 < rest.len() {
            let unit = rest[i + 1].to_ascii_lowercase();
            if matches!(unit.as_str(), "d" | "day" | "days" | "w" | "week" | "weeks") {
                let combined = format!("{p}{unit}");
                match parse_duration_token(&combined) {
                    Some(Ok(d)) => {
                        days = d;
                        i += 2;
                        continue;
                    }
                    Some(Err(m)) => return Some(Command::Error(m)),
                    None => {}
                }
            }
        }
        return Some(Command::Error(format!("Unrecognised \"{p}\". Expected USDC, XLM, or a duration like 14d or 2w. {USAGE}")));
    }

    if !(MIN_DAYS..=MAX_DAYS).contains(&days) {
        return Some(Command::Error(format!(
            "Duration must be between {MIN_DAYS}d and {MAX_DAYS}d (got {days}d), e.g. /bounty 50 USDC 14d."
        )));
    }

    let amount = match parse_amount_for(amt_str, token) {
        Ok(a) => a,
        Err(m) => return Some(Command::Error(m)),
    };

    Some(Command::Fund { amount, token, days })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fund(amount: i128, token: TokenSymbol, days: u32) -> Option<Command> {
        Some(Command::Fund { amount, token, days })
    }

    #[test]
    fn table_driven_command_parser_cases() {
        let accepted: Vec<(&str, Option<Command>)> = vec![
            ("/bounty 50", fund(500_000_000, TokenSymbol::Usdc, 14)),
            ("/Bounty 50", fund(500_000_000, TokenSymbol::Usdc, 14)),
            ("/BOUNTY 50 usdc", fund(500_000_000, TokenSymbol::Usdc, 14)),
            ("/bounty 50usdc", fund(500_000_000, TokenSymbol::Usdc, 14)),
            ("/bounty 25.5xlm", fund(255_000_000, TokenSymbol::Xlm, 14)),
            ("/bounty 2.5 XLM 2w", fund(25_000_000, TokenSymbol::Xlm, 14)),
            ("/bounty 1,000 USDC", fund(10_000_000_000, TokenSymbol::Usdc, 14)),
            ("/bounty 1,000.25 USDC 30d", fund(10_002_500_000, TokenSymbol::Usdc, 30)),
            ("/bounty 10 30d XLM", fund(100_000_000, TokenSymbol::Xlm, 30)),
            ("/bounty  50  USDC  14 days", fund(500_000_000, TokenSymbol::Usdc, 14)),
            ("/bounty 50 USDC 1 day", fund(500_000_000, TokenSymbol::Usdc, 1)),
            ("/bounty 50 USDC 2 weeks", fund(500_000_000, TokenSymbol::Usdc, 14)),
            ("/bounty 50 USDC 1 week", fund(500_000_000, TokenSymbol::Usdc, 7)),
            ("/bounty 0.001 USDC", fund(10_000, TokenSymbol::Usdc, 14)),
            ("/bounty 1,000,000 XLM 365d", fund(10_000_000_000_000, TokenSymbol::Xlm, 365)),
            ("\n\n  /bounty 50\nmore text", fund(500_000_000, TokenSymbol::Usdc, 14)),
            ("<!-- comment -->\n/bounty 50", fund(500_000_000, TokenSymbol::Usdc, 14)),
            ("<!--\nmulti-line\n-->\n/bounty 20 XLM", fund(200_000_000, TokenSymbol::Xlm, 14)),
            ("/bounty", Some(Command::Help)),
            ("/bounty HELP", Some(Command::Help)),
            ("/bounty review", Some(Command::Review)),
            ("/bounty REVIEW", Some(Command::Review)),
            ("/bounty dispute PR broken", Some(Command::Dispute { reason: "PR broken".into() })),
            ("/bounty topup 25", Some(Command::Topup { amount: 250_000_000 })),
            ("/bounty TOPUP 0.5", Some(Command::Topup { amount: 5_000_000 })),
            ("/bounty topup 1,000", Some(Command::Topup { amount: 10_000_000_000 })),
        ];
        for (input, expected) in &accepted {
            assert_eq!(parse_command(input), *expected, "accepted case failed: {input}");
        }

        let ignored = [
            "",
            "   \n  ",
            "looks good to me",
            "/bountyx 5",
            "thanks!\n/bounty 5",
            "> /bounty 50",
            "`/bounty 50`",
            "```\n/bounty 50\n```",
            "~~~\n/bounty 50\n~~~",
            "<!-- /bounty 50 -->",
        ];
        for input in ignored {
            assert_eq!(parse_command(input), None, "ignored case failed: {input}");
        }

        let rejected: Vec<(&str, &str)> = vec![
            ("/bounty 0", "greater than zero"),
            ("/bounty -5", "greater than zero"),
            ("/bounty 1,5", "Ambiguous"),
            ("/bounty 1,00", "Ambiguous"),
            ("/bounty 1.12345678 USDC", "Too many decimal"),
            ("/bounty 0.0001 USDC", "out of range"),
            ("/bounty 2000000 USDC", "out of range"),
            ("/bounty 50 EURO", "Unrecognised"),
            ("/bounty 50euro", "Unsupported token"),
            ("/bounty 50 0d", "between 1d and 365d"),
            ("/bounty 50 400d", "between 1d and 365d"),
            ("/bounty 50 60w", "between 1d and 365d"),
            ("/bounty halp", "Did you mean `/bounty help`"),
            ("/bounty disput", "Did you mean `/bounty dispute`"),
            ("/bounty reveiw", "Did you mean `/bounty review`"),
            ("/bounty topu", "Did you mean `/bounty topup`"),
            ("/bounty abc", "Invalid amount"),
            ("/bounty dispute", "Please give a reason"),
            ("/bounty topup", "Please give an amount"),
            ("/bounty topup 0", "greater than zero"),
            ("/bounty topup abc", "Invalid amount"),
            ("/bounty 10 foo", "Unrecognised"),
            ("/bounty 10 20", "Unrecognised"),
            ("/bounty 10..20", "Invalid amount"),
        ];
        assert!(accepted.len() + ignored.len() + rejected.len() >= 60);
        for (input, needle) in &rejected {
            match parse_command(input) {
                Some(Command::Error(msg)) => assert!(msg.contains(*needle), "expected \"{needle}\" in error for \"{input}\", got: {msg}"),
                other => panic!("expected error for \"{input}\", got: {other:?}"),
            }
        }
    }

    #[test]
    fn parser_never_panics_on_arbitrary_strings() {
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let alphabet = b"/bounty 0123456789.,-USDCXLMdw><`~!\n\t ";
        for _ in 0..500 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let len = (seed as usize) % 64;
            let mut s = String::with_capacity(len + 8);
            if seed % 3 == 0 {
                s.push_str("/bounty ");
            }
            for _ in 0..len {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let ch = alphabet[(seed as usize) % alphabet.len()] as char;
                s.push(ch);
            }
            let _ = parse_command(&s);
        }
    }
}
