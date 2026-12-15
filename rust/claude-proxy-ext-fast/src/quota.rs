//! Single-pass streaming JSON quota aggregator and ReDoS-free `wmic` / `netstat` parsers.
//! Uses zero-buffering `serde::de::Visitor`s (no `#[serde(untagged)]` AST buffering) and
//! maintains 100% behavioral parity with `lib/quota.js`.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelQuota {
    pub id: String,
    pub quota: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountSummaryRow {
    pub email: Option<String>,
    #[serde(rename = "claudePct")]
    pub claude_pct: Option<i32>,
    #[serde(rename = "geminiPct")]
    pub gemini_pct: Option<i32>,
    #[serde(rename = "claudeReset")]
    pub claude_reset: Option<String>,
    #[serde(rename = "geminiReset")]
    pub gemini_reset: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AggregatedQuota {
    #[serde(rename = "claudeQuota")]
    pub claude_quota: Option<i32>,
    #[serde(rename = "geminiQuota")]
    pub gemini_quota: Option<i32>,
    #[serde(rename = "claudeModels")]
    pub claude_models: Vec<ModelQuota>,
    #[serde(rename = "geminiModels")]
    pub gemini_models: Vec<ModelQuota>,
    #[serde(rename = "sortedAccounts")]
    pub sorted_accounts: Vec<AccountSummaryRow>,
    #[serde(rename = "totalAccounts")]
    pub total_accounts: u32,
}

fn empty_quota() -> AggregatedQuota {
    AggregatedQuota {
        claude_quota: None,
        gemini_quota: None,
        claude_models: Vec::new(),
        gemini_models: Vec::new(),
        sorted_accounts: Vec::new(),
        total_accounts: 0,
    }
}

#[inline]
fn f64_to_pct(val: f64) -> Option<i32> {
    if !val.is_finite() {
        return None;
    }
    let scaled = val * 100.0;
    if !scaled.is_finite() {
        return None;
    }
    let rounded = (scaled + 0.5).floor();
    if !rounded.is_finite() || rounded < i32::MIN as f64 || rounded > i32::MAX as f64 {
        return None;
    }
    Some(rounded as i32)
}

struct OptPercent(Option<i32>);

impl<'de> Deserialize<'de> for OptPercent {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptPercent;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a fraction number or numeric string")
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(OptPercent(f64_to_pct(v)))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(OptPercent(f64_to_pct(v as f64)))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(OptPercent(f64_to_pct(v as f64)))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                let t = v.trim();
                if t.is_empty() {
                    return Ok(OptPercent(None));
                }
                Ok(OptPercent(t.parse::<f64>().ok().and_then(f64_to_pct)))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> { Ok(OptPercent(None)) }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> { Ok(OptPercent(None)) }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> { Ok(OptPercent(None)) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptPercent(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptPercent(None))
            }
        }
        d.deserialize_any(V)
    }
}

struct OptString(Option<String>);

impl<'de> Deserialize<'de> for OptString {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptString;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an optional string")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(OptString(Some(v.to_string())))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(OptString(Some(v)))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> { Ok(OptString(None)) }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> { Ok(OptString(None)) }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> { Ok(OptString(None)) }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> { Ok(OptString(None)) }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> { Ok(OptString(None)) }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> { Ok(OptString(None)) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptString(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptString(None))
            }
        }
        d.deserialize_any(V)
    }
}

struct OptU64(Option<u64>);

impl<'de> Deserialize<'de> for OptU64 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptU64;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an optional u64")
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> { Ok(OptU64(Some(v))) }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(OptU64(if v > 0 { Some(v as u64) } else { None }))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(OptU64(if v.is_finite() && v > 0.0 { Some(v.floor() as u64) } else { None }))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> { Ok(OptU64(None)) }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> { Ok(OptU64(None)) }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> { Ok(OptU64(None)) }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> { Ok(OptU64(None)) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptU64(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptU64(None))
            }
        }
        d.deserialize_any(V)
    }
}

struct LimitInfo {
    pct: Option<i32>,
    reset: Option<String>,
}

impl<'de> Deserialize<'de> for LimitInfo {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = LimitInfo;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a model limit info object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut pct = None;
                let mut reset = None;
                while let Some(key) = map.next_key::<&str>()? {
                    match key {
                        "remainingFraction" => pct = map.next_value::<OptPercent>()?.0,
                        "resetTime" => {
                            if let Some(s) = map.next_value::<OptString>()?.0 {
                                if !s.is_empty() {
                                    reset = Some(s);
                                }
                            }
                        }
                        _ => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(LimitInfo { pct, reset })
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> { Ok(LimitInfo { pct: None, reset: None }) }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> { Ok(LimitInfo { pct: None, reset: None }) }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> { Ok(LimitInfo { pct: None, reset: None }) }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> { Ok(LimitInfo { pct: None, reset: None }) }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> { Ok(LimitInfo { pct: None, reset: None }) }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> { Ok(LimitInfo { pct: None, reset: None }) }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> { Ok(LimitInfo { pct: None, reset: None }) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(LimitInfo { pct: None, reset: None })
            }
        }
        d.deserialize_any(V)
    }
}

struct ParsedLimits {
    valid: bool,
    claude_pct: Option<i32>,
    claude_reset: Option<String>,
    gemini_pct: Option<i32>,
    gemini_reset: Option<String>,
    /// Pairs of (model_id, pct) for updating global mins ONLY if account status == "ok"
    entries: Vec<(String, i32)>,
}

impl<'de> Deserialize<'de> for ParsedLimits {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = ParsedLimits;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("limits map")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut c_pct: Option<i32> = None;
                let mut c_reset: Option<String> = None;
                let mut g_pct: Option<i32> = None;
                let mut g_reset: Option<String> = None;
                let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(6));

                while let Some((model_id, info)) = map.next_entry::<String, LimitInfo>()? {
                    let Some(pct) = info.pct else {
                        continue;
                    };
                    if model_id.contains("claude") {
                        if c_pct.is_none_or(|cur| pct < cur) {
                            c_pct = Some(pct);
                            c_reset = info.reset;
                        } else if c_pct == Some(pct) && c_reset.is_none() && info.reset.is_some() {
                            c_reset = info.reset;
                        }
                    } else if model_id.contains("gemini") {
                        if g_pct.is_none_or(|cur| pct < cur) {
                            g_pct = Some(pct);
                            g_reset = info.reset;
                        } else if g_pct == Some(pct) && g_reset.is_none() && info.reset.is_some() {
                            g_reset = info.reset;
                        }
                    }
                    entries.push((model_id, pct));
                }

                Ok(ParsedLimits {
                    valid: true,
                    claude_pct: c_pct,
                    claude_reset: c_reset,
                    gemini_pct: g_pct,
                    gemini_reset: g_reset,
                    entries,
                })
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> { Ok(Self::invalid()) }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> { Ok(Self::invalid()) }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> { Ok(Self::invalid()) }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> { Ok(Self::invalid()) }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> { Ok(Self::invalid()) }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> { Ok(Self::invalid()) }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> { Ok(Self::invalid()) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(Self::invalid())
            }
        }
        impl V {
            fn invalid() -> ParsedLimits {
                ParsedLimits {
                    valid: false,
                    claude_pct: None,
                    claude_reset: None,
                    gemini_pct: None,
                    gemini_reset: None,
                    entries: Vec::new(),
                }
            }
        }
        d.deserialize_any(V)
    }
}

struct AccountSeed<'a> {
    model_mins: &'a mut HashMap<String, i32>,
    sorted_accounts: &'a mut Vec<AccountSummaryRow>,
}

impl<'de> DeserializeSeed<'de> for &mut AccountSeed<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        struct V<'a, 'b>(&'a mut AccountSeed<'b>);
        impl<'de> Visitor<'de> for V<'_, '_> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an account object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
                let mut email: Option<String> = None;
                let mut is_ok = false;
                let mut limits: Option<ParsedLimits> = None;

                while let Some(key) = map.next_key::<&str>()? {
                    match key {
                        "email" => email = map.next_value::<OptString>()?.0,
                        "status" => {
                            is_ok = matches!(map.next_value::<OptString>()?.0.as_deref(), Some("ok"));
                        }
                        "limits" => {
                            let pl = map.next_value::<ParsedLimits>()?;
                            if pl.valid {
                                limits = Some(pl);
                            }
                        }
                        _ => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }

                if is_ok {
                    if let Some(pl) = limits {
                        for (model_id, pct) in pl.entries {
                            if let Some(existing) = self.0.model_mins.get_mut(&model_id) {
                                if pct < *existing {
                                    *existing = pct;
                                }
                            } else {
                                self.0.model_mins.insert(model_id, pct);
                            }
                        }
                        self.0.sorted_accounts.push(AccountSummaryRow {
                            email,
                            claude_pct: pl.claude_pct,
                            gemini_pct: pl.gemini_pct,
                            claude_reset: pl.claude_reset,
                            gemini_reset: pl.gemini_reset,
                        });
                    }
                }
                Ok(())
            }
            fn visit_unit<E: de::Error>(self) -> Result<(), E> { Ok(()) }
            fn visit_none<E: de::Error>(self) -> Result<(), E> { Ok(()) }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> { Ok(()) }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> { Ok(()) }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> { Ok(()) }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> { Ok(()) }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> { Ok(()) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(())
            }
        }
        d.deserialize_any(V(self))
    }
}

struct AccountsArraySeed<'a> {
    model_mins: &'a mut HashMap<String, i32>,
    sorted_accounts: &'a mut Vec<AccountSummaryRow>,
    raw_count: &'a mut u64,
    was_array: &'a mut bool,
}

impl<'de> DeserializeSeed<'de> for AccountsArraySeed<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        struct V<'a>(AccountsArraySeed<'a>);
        impl<'de> Visitor<'de> for V<'_> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("accounts array")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                *self.0.was_array = true;
                let mut seed = AccountSeed {
                    model_mins: self.0.model_mins,
                    sorted_accounts: self.0.sorted_accounts,
                };
                while seq.next_element_seed(&mut seed)?.is_some() {
                    *self.0.raw_count += 1;
                }
                Ok(())
            }
            fn visit_unit<E: de::Error>(self) -> Result<(), E> { Ok(()) }
            fn visit_none<E: de::Error>(self) -> Result<(), E> { Ok(()) }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> { Ok(()) }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> { Ok(()) }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> { Ok(()) }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> { Ok(()) }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> { Ok(()) }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(())
            }
        }
        d.deserialize_any(V(self))
    }
}

/// Single-pass streaming parser & aggregator for `/account-limits` JSON responses.
pub fn process_quota_json(raw_json: &str) -> Result<AggregatedQuota, String> {
    struct RootVisitor;
    impl<'de> Visitor<'de> for RootVisitor {
        type Value = AggregatedQuota;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("account-limits JSON payload")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut model_mins: HashMap<String, i32> = HashMap::new();
            let mut sorted_accounts: Vec<AccountSummaryRow> = Vec::new();
            let mut raw_count: u64 = 0;
            let mut was_array = false;
            let mut total_override: Option<u64> = None;

            while let Some(key) = map.next_key::<&str>()? {
                match key {
                    "accounts" => {
                        map.next_value_seed(AccountsArraySeed {
                            model_mins: &mut model_mins,
                            sorted_accounts: &mut sorted_accounts,
                            raw_count: &mut raw_count,
                            was_array: &mut was_array,
                        })?;
                    }
                    "totalAccounts" => {
                        total_override = map.next_value::<OptU64>()?.0;
                    }
                    _ => {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
            }

            if !was_array || raw_count == 0 {
                return Ok(empty_quota());
            }

            let mut claude_quota: Option<i32> = None;
            let mut gemini_quota: Option<i32> = None;
            let mut claude_map: BTreeMap<String, i32> = BTreeMap::new();
            let mut gemini_map: BTreeMap<String, i32> = BTreeMap::new();

            for (model_id, min_pct) in model_mins {
                if model_id.contains("claude") {
                    claude_quota = Some(claude_quota.map_or(min_pct, |cur| cur.min(min_pct)));
                    claude_map.insert(model_id, min_pct);
                } else if model_id.contains("gemini") {
                    gemini_quota = Some(gemini_quota.map_or(min_pct, |cur| cur.min(min_pct)));
                    gemini_map.insert(model_id, min_pct);
                }
            }

            sorted_accounts.sort_by(|a, b| {
                let ap = a.claude_pct.unwrap_or(-1);
                let bp = b.claude_pct.unwrap_or(-1);
                bp.cmp(&ap)
            });

            let total_accounts = total_override.filter(|&n| n > 0).unwrap_or(raw_count) as u32;

            Ok(AggregatedQuota {
                claude_quota,
                gemini_quota,
                claude_models: claude_map
                    .into_iter()
                    .map(|(id, quota)| ModelQuota { id, quota })
                    .collect(),
                gemini_models: gemini_map
                    .into_iter()
                    .map(|(id, quota)| ModelQuota { id, quota })
                    .collect(),
                sorted_accounts,
                total_accounts,
            })
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> { Ok(empty_quota()) }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> { Ok(empty_quota()) }
        fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> { Ok(empty_quota()) }
        fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> { Ok(empty_quota()) }
        fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> { Ok(empty_quota()) }
        fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> { Ok(empty_quota()) }
        fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> { Ok(empty_quota()) }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(empty_quota())
        }
    }

    let mut de = serde_json::Deserializer::from_str(raw_json);
    let result = de.deserialize_any(RootVisitor).map_err(|e| e.to_string())?;
    de.end().map_err(|e| e.to_string())?;
    Ok(result)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmicProcessInfo {
    pub pid: u32,
    pub csrf_token: String,
    pub command_line: String,
}

fn extract_csrf_token(cmd: &str) -> Option<&str> {
    let b = cmd.as_bytes();
    let needle = b"--csrf_token";
    if b.len() < needle.len() + 2 {
        return None;
    }
    let mut i = 0;
    while i + needle.len() < b.len() {
        if b[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            let mut j = i + needle.len();
            let sep_start = j;
            while j < b.len() && (b[j] == b'=' || b[j].is_ascii_whitespace()) {
                j += 1;
            }
            if j > sep_start && j < b.len() {
                let tok_start = j;
                while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'"' {
                    j += 1;
                }
                if j > tok_start {
                    return Some(&cmd[tok_start..j]);
                }
            }
        }
        i += 1;
    }
    None
}

/// Linear-time ReDoS-free parser for `wmic process ... /format:list` output.
pub fn parse_wmic_output(stdout: &str) -> Option<WmicProcessInfo> {
    if stdout.trim().is_empty() {
        return None;
    }

    let mut command_line: Option<&str> = None;
    let mut pid: u32 = 0;

    let check_record = |cmd: &Option<&str>, pid: u32| -> Option<WmicProcessInfo> {
        let c = (*cmd)?;
        if c.is_empty() || pid == 0 {
            return None;
        }
        let tok = extract_csrf_token(c)?;
        Some(WmicProcessInfo {
            pid,
            csrf_token: tok.to_string(),
            command_line: c.to_string(),
        })
    };

    for raw_line in stdout.split('\n') {
        let line = raw_line.trim_matches(|c: char| c == '\r' || c.is_whitespace());
        if line.is_empty() {
            if let Some(found) = check_record(&command_line, pid) {
                return Some(found);
            }
            command_line = None;
            pid = 0;
            continue;
        }
        if let Some(val) = line.strip_prefix("CommandLine=") {
            command_line = Some(val);
        } else if let Some(val) = line.strip_prefix("ProcessId=") {
            let digits: String = val
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            pid = digits.parse::<u32>().unwrap_or(0);
        }
    }

    check_record(&command_line, pid)
}

/// Linear-time IPv4/IPv6 `netstat -ano` LISTENING port parser with optional exact PID filter.
pub fn parse_netstat_ports(stdout: &str, wanted_pid: Option<i64>) -> Vec<u32> {
    if stdout.is_empty() {
        return Vec::new();
    }
    let mut ports: Vec<u32> = Vec::new();
    for raw_line in stdout.split('\n') {
        let line = raw_line.trim();
        if line.is_empty() || !line.contains("LISTENING") {
            continue;
        }
        let toks: Vec<&str> = line.split_ascii_whitespace().collect();
        for idx in 2..toks.len() {
            if toks[idx] != "LISTENING" {
                continue;
            }
            let local_addr = toks[idx - 2];
            let foreign_addr = toks[idx - 1];
            if !foreign_addr
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b':' | b'[' | b']' | b'*'))
            {
                continue;
            }
            let Some(colon) = local_addr.rfind(':') else {
                continue;
            };
            let port_str = &local_addr[colon + 1..];
            if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let Ok(port) = port_str.parse::<u32>() else {
                continue;
            };
            if let Some(wp) = wanted_pid {
                let row_pid = toks.get(idx + 1).and_then(|s| s.parse::<i64>().ok());
                if row_pid != Some(wp) {
                    continue;
                }
            }
            ports.push(port);
            break;
        }
    }
    ports.sort_unstable();
    ports.dedup();
    ports
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_process_quota_json() {
        let raw = r#"{
            "totalAccounts": 3,
            "accounts": [
                {"email":"alice@example.com","status":"ok","limits":{"claude-opus-4-5-thinking":{"remainingFraction":0.8,"resetTime":"2026-01-01T05:00:00Z"},"claude-sonnet-4-5-thinking":{"remainingFraction":0.5},"gemini-3-pro-high":{"remainingFraction":1}}},
                {"email":"bob@example.com","status":"ok","limits":{"claude-opus-4-5-thinking":{"remainingFraction":0.2},"gemini-3-pro-high":{"remainingFraction":0.333},"gemini-3-flash":{"remainingFraction":null},"gemini-bad":{"remainingFraction":{}}}},
                null,
                "junk",
                {"email":"carol@example.com","status":"error","limits":{"claude-opus-4-5-thinking":{"remainingFraction":0}}}
            ]
        }"#;
        let q = process_quota_json(raw).unwrap();
        assert_eq!(q.claude_quota, Some(20));
        assert_eq!(q.gemini_quota, Some(33));
        assert_eq!(q.total_accounts, 3);
        assert_eq!(q.claude_models.len(), 2);
        assert_eq!(q.gemini_models.len(), 1);
        assert_eq!(q.sorted_accounts[0].email.as_deref(), Some("alice@example.com"));
        assert_eq!(q.sorted_accounts[0].claude_pct, Some(50));
    }

    #[test]
    fn test_wmic_cr_cr_lf_and_long_cr_linear() {
        let raw = "\r\r\nCommandLine=C:\\ag\\language_server.exe --csrf_token first-tok\r\r\nProcessId=10\r\r\n\r\r\nCommandLine=C:\\other.exe\r\r\nProcessId=20\r\r\n";
        let info = parse_wmic_output(raw).unwrap();
        assert_eq!(info.pid, 10);
        assert_eq!(info.csrf_token, "first-tok");

        let cr_stress = "\r".repeat(10_000);
        assert!(parse_wmic_output(&cr_stress).is_none());
    }

    #[test]
    fn test_netstat_exact_pid() {
        let out = "  TCP    127.0.0.1:53000        0.0.0.0:0              LISTENING       4242\r\n\
                   TCP    [::1]:42101            [::]:0                 LISTENING       4242\r\n\
                   TCP    127.0.0.1:4242         0.0.0.0:0              LISTENING       999\r\n\
                   TCP    127.0.0.1:61000        0.0.0.0:0              LISTENING       42421\r\n";
        assert_eq!(parse_netstat_ports(out, Some(4242)), vec![42101, 53000]);
        assert_eq!(parse_netstat_ports(out, None), vec![4242, 42101, 53000, 61000]);
    }
}
