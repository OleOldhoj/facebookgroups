//! Logs of programs on other people's computers (now: the Facebook Stories screensaver), instead of a log.txt over there.
//!   POST /api/log?app=NAME&pc=ID&version=V   text, one entry per line, each may start with "YYYY-MM-DD HH:MM:SS " in UTC
//!   GET  /logs                               the owner reads them
//! The sender needs no key: the programs are public, so a key inside would be too. Size and lines per address are limited instead.
use crate::{Cx, h, json_error, views};
use smallweb::*;
use std::{collections::HashMap, sync::Mutex};

const MAX_BYTES: usize = 128 << 10;
const LINES_PER_HOUR: usize = 3000;
const DAYS: i64 = 30;
const KEEP: i64 = 50_000;
const SHOW: i64 = 3000;

/// Lines per address this hour. Only in memory: addresses are not stored.
static SENT: Mutex<Option<(i64, HashMap<String, usize>)>> = Mutex::new(None);

fn too_many(ip: &str, lines: usize) -> bool {
    let hour = php::time() / 3600;
    let mut sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
    if sent.as_ref().is_none_or(|(h, _)| *h != hour) {
        *sent = Some((hour, HashMap::new()));
    }
    let n = sent.as_mut().unwrap().1.entry(ip.into()).or_default();
    *n += lines;
    *n > LINES_PER_HOUR
}

/// Time and text of one line. A missing or impossible time becomes the time it arrived.
fn entry(line: &str, oldest: &str, now: &str) -> (String, String) {
    let (at, text) = match re!(r"^(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d) (.*)$").captures(line) {
        Some(m) if &m[1] >= oldest && &m[1] <= now => (m[1].to_string(), m[2].to_string()),
        Some(m) => (now.to_string(), m[2].to_string()),
        None => (now.to_string(), line.to_string()),
    };
    // The programs hide Facebook logins themselves; this is for the day one forgets.
    let text = re!(r"EAA[A-Za-z0-9]{10,}").replace_all(&text, "[hidden]");
    (at, php::cut(&text, 2000))
}

pub fn receive(cx: &Cx) -> R {
    if !cx.req.is_post() {
        return json_error(405, "send with POST");
    }
    let (app, pc, version) = (cx.req.query("app"), cx.req.query("pc"), cx.req.query("version"));
    if !re!(r"^[a-z0-9-]{1,40}$").is_match(app) || !re!(r"^[a-f0-9]{32}$").is_match(pc) {
        return json_error(400, "app or pc is missing or wrong");
    }
    if cx.req.body.len() > MAX_BYTES {
        return json_error(413, "too large");
    }
    let body = String::from_utf8_lossy(&cx.req.body);
    let lines: Vec<&str> = body.trim_start_matches('\u{feff}').lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    if too_many(&cx.req.ip, lines.len()) {
        return json_error(429, "too many lines, try again in an hour");
    }
    let (oldest, now) = (date("Y-m-d H:i:s", php::time() - DAYS * 86400), now());
    cx.db.locked(|| -> R<()> {
        for l in &lines {
            let (at, text) = entry(l, &oldest, &now);
            cx.db.run("INSERT INTO app_log(at, app, pc, version, text) VALUES(?,?,?,?,?)", json!([at, app, pc, php::cut(version, 40), text]))?;
        }
        cx.db.run("DELETE FROM app_log WHERE at < ? OR id <= (SELECT MAX(id) FROM app_log) - ?", json!([oldest, KEEP]))?;
        Ok(())
    })?;
    Ok(json_out(&json!({"ok": true, "lines": lines.len()})))
}

pub fn view(cx: &mut Cx) -> R {
    let rows = cx.db.all("SELECT at, app, pc, version, text FROM app_log ORDER BY at DESC, id DESC LIMIT ?", json!([SHOW]))?;
    let mut out = format!(r#"<h2 class="h" id="logs-title">Logs <span class="muted">newest {SHOW} lines, kept {DAYS} days</span></h2>"#);
    if rows.is_empty() {
        out += r#"<div class="empty">Nothing yet. Lines show up here as soon as a program sends them.</div>"#;
        return views::layout(cx, "Logs", "/logs", &out);
    }
    out += r#"<div class="table" tabindex="0" role="region" aria-labelledby="logs-title"><table class="log" id="logs"><thead><tr><th>Time</th><th>Program</th><th>Computer</th><th>Message</th></tr></thead><tbody>"#;
    for (n, r) in rows.iter().enumerate() {
        let (at, text) = (s(&r["at"]), s(&r["text"]));
        let bad = if re!(r"ERROR|CRASH|FAILED|error [A-Z]+\d+").is_match(&text) { r#" class="bad""# } else { "" };
        // data-order: the newest first, and lines of the same second stay in the order they were written
        out += &format!(r#"<tr{bad}><td data-order="{}"><time datetime="{}Z">{} UTC</time></td><td>{} <span class="muted">{}</span></td><td>{}</td><td>{}</td></tr>"#,
            rows.len() - n, h(&at.replace(' ', "T")), h(&at), h(&s(&r["app"])), h(s(&r["version"]).split('+').next().unwrap_or("")), h(&s(&r["pc"])[..8]), h(&text));
    }
    out += r#"</tbody></table></div><script src="/assets/jquery.min.js" defer></script><script src="/assets/dataTables.min.js" defer></script><script src="/assets/logs.js" defer></script>"#;
    views::layout(cx, "Logs", "/logs", &out)
}

#[cfg(test)]
#[test]
fn lines() {
    let e = |l: &str| entry(l, "2026-12-01 00:00:00", "2026-12-27 12:00:00");
    let own = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(e("2026-12-27 11:00:00 Started"), own("2026-12-27 11:00:00", "Started"));
    assert_eq!(e("2031-01-01 00:00:00 x"), own("2026-12-27 12:00:00", "x"));
    assert_eq!(e("Build EAAabcdefghijkl1 ok"), own("2026-12-27 12:00:00", "Build [hidden] ok"));
    assert!(!too_many("t", LINES_PER_HOUR) && too_many("t", 1) && !too_many("other", 1));
}
