use std::path::{Path, PathBuf};

use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct Meta {
    pub level: f64,
    pub street_cred: f64,
    pub attributes: [f64; 5],
    pub life_path: String,
    pub gender: String,
    pub difficulty: String,
    pub play_time: f64,
    pub stamp: String,
    pub when: Option<chrono::NaiveDateTime>,
    pub quest: String,
    pub dlc: Vec<String>,
    pub modded: bool,
    pub modio: usize,
    pub patch: String,
    pub game_version: i64,
    pub save_version: i64,
    pub playthrough: String,
    pub point_of_no_return: bool,
    pub end_game: bool,
    pub story_mode: bool,
}

pub const ATTRIBUTES: [(&str, &str); 5] = [("strength", "Body"), ("reflexes", "Reflexes"), ("technicalAbility", "Technical Ability"), ("intelligence", "Intelligence"), ("cool", "Cool")];

pub fn file_in(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(u32, PathBuf)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(mid) = name.strip_prefix("metadata.").and_then(|r| r.strip_suffix(".json")) else { continue };
        let n = mid.parse::<u32>().unwrap_or(0);
        if best.as_ref().map(|(b, _)| n > *b).unwrap_or(true) {
            best = Some((n, e.path()));
        }
    }
    best.map(|(_, p)| p)
}

fn text(m: &Value, key: &str) -> String {
    m.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn num(m: &Value, key: &str) -> f64 {
    m.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn flag(m: &Value, key: &str) -> bool {
    m.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub fn quest_label(entry: &str) -> String {
    let parts: Vec<&str> = entry.split('/').filter(|p| !p.is_empty()).collect();
    let start = parts.iter().position(|p| *p == "quests").map(|i| i + 1).unwrap_or(0);
    let id = parts.iter().skip(start).position(|p| {
        let lead: String = p.chars().take_while(|c| c.is_ascii_lowercase()).collect();
        !lead.is_empty() && p[lead.len()..].starts_with(|c: char| c.is_ascii_digit())
    });
    let Some(i) = id.map(|i| i + start) else { return parts.last().map(|s| s.replace('_', " ")).unwrap_or_default() };
    let q = parts[i];
    let (code, name) = q.split_once('_').unwrap_or((q, ""));
    let mut out = code.to_uppercase();
    if !name.is_empty() {
        out.push(' ');
        out.push_str(&name.replace('_', " "));
    }
    if let Some(step) = parts.get(i + 1..).filter(|r| !r.is_empty()) {
        out.push_str(": ");
        out.push_str(&step.join(" / ").replace('_', " "));
    }
    out.trim().to_string()
}

pub fn parse(raw: &str) -> Result<Meta, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("metadata is not valid JSON: {e}"))?;
    let m = v.get("Data").and_then(|d| d.get("metadata")).ok_or("metadata has no Data.metadata block")?;
    let stamp = text(m, "timestampString");
    let when = chrono::NaiveDateTime::parse_from_str(&stamp, "%H:%M:%S, %d.%m.%Y").ok();
    let mut attributes = [0.0; 5];
    for (k, (key, _)) in ATTRIBUTES.iter().enumerate() {
        attributes[k] = num(m, key);
    }
    let dlc = m.get("additionalContentIds").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    Ok(Meta {
        level: num(m, "level"),
        street_cred: num(m, "streetCred"),
        attributes,
        life_path: text(m, "lifePath"),
        gender: text(m, "bodyGender"),
        difficulty: text(m, "difficulty"),
        play_time: num(m, "playTime"),
        stamp,
        when,
        quest: quest_label(&text(m, "trackedQuestEntry")),
        dlc,
        modded: flag(m, "isModded"),
        modio: m.get("enabledModioInfo").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
        patch: text(m, "buildPatch"),
        game_version: m.get("gameVersion").and_then(Value::as_i64).unwrap_or(0),
        save_version: m.get("saveVersion").and_then(Value::as_i64).unwrap_or(0),
        playthrough: text(m, "playthroughID"),
        point_of_no_return: flag(m, "isPointOfNoReturn"),
        end_game: flag(m, "isEndGameSave"),
        story_mode: flag(m, "isStoryMode"),
    })
}

pub fn read(file: &Path) -> Result<Meta, String> {
    let raw = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    parse(raw.trim_start_matches('\u{feff}'))
}

fn value_span(raw: &str, key: &str) -> Result<(usize, usize), String> {
    let needle = format!("\"{key}\"");
    let hits: Vec<usize> = raw.match_indices(&needle).map(|(i, _)| i).collect();
    if hits.len() != 1 {
        return Err(format!("metadata has {} \"{key}\" entries, expected one", hits.len()));
    }
    let mut i = hits[0] + needle.len();
    let b = raw.as_bytes();
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    if b.get(i) != Some(&b':') {
        return Err(format!("\"{key}\" is not followed by a value"));
    }
    i += 1;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    while i < b.len() && !matches!(b[i], b',' | b'}' | b']' | b'\r' | b'\n') {
        i += 1;
    }
    let mut end = i;
    while end > start && b[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    Ok((start, end))
}

pub fn with_value(raw: &str, key: &str, value: &str) -> Result<String, String> {
    let (s, e) = value_span(raw, key)?;
    let out = format!("{}{}{}", &raw[..s], value, &raw[e..]);
    let v: Value = serde_json::from_str(out.trim_start_matches('\u{feff}')).map_err(|e| format!("the changed metadata is not valid JSON: {e}"))?;
    let want: Value = serde_json::from_str(value).map_err(|e| e.to_string())?;
    let got = v.get("Data").and_then(|d| d.get("metadata")).and_then(|m| m.get(key));
    if got != Some(&want) {
        return Err(format!("\"{key}\" did not change as expected"));
    }
    Ok(out)
}

pub fn old_value(raw: &str, key: &str) -> Result<String, String> {
    let (s, e) = value_span(raw, key)?;
    Ok(raw[s..e].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "{\n    \"RootType\": \"SaveMetadataContainer\",\n    \"Data\": {\n        \"metadata\": {\n            \"name\": \"AutoSave-0\",\n            \"level\": 37.0,\n            \"streetCred\": 50.0,\n            \"strength\": 20.0,\n            \"isModded\": true,\n            \"timestampString\": \"03:35:29, 25.11.2026\",\n            \"trackedQuestEntry\": \"quests/main_quest/act_01/q103_warhead/panam/go_to_panam\",\n            \"additionalContentIds\": [\n                \"EP1\"\n            ],\n            \"enabledModioInfo\": [],\n            \"playTime\": 110351.5563364\n        }\n    }\n}";

    #[test]
    fn reads_the_fields_the_list_shows() {
        let m = parse(SAMPLE).unwrap();
        assert_eq!(m.level, 37.0);
        assert!(m.modded);
        assert_eq!(m.dlc, vec!["EP1"]);
        assert_eq!(m.when.unwrap().to_string(), "2026-11-25 03:35:29");
        assert_eq!(m.quest, "Q103 warhead: panam / go to panam");
    }

    #[test]
    fn changes_one_value_and_nothing_else() {
        let out = with_value(SAMPLE, "isModded", "false").unwrap();
        assert_eq!(out, SAMPLE.replace("\"isModded\": true", "\"isModded\": false"));
        assert!(!parse(&out).unwrap().modded);
        let lvl = with_value(SAMPLE, "level", "50.0").unwrap();
        assert!(lvl.contains("\"level\": 50.0,"));
        assert!(with_value(SAMPLE, "nope", "1").is_err());
    }

    #[test]
    fn quest_labels_read_well() {
        assert_eq!(quest_label("quests/minor_quest/mq010/talk"), "MQ010: talk");
        assert_eq!(quest_label(""), "");
        assert_eq!(quest_label("quests/side_quests/sq025_delamain/x"), "SQ025 delamain: x");
        assert_eq!(quest_label("ep1/quests/main_quest/q303_baron/02_nighthawks"), "Q303 baron: 02 nighthawks");
    }
}
