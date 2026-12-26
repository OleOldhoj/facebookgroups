//! Claude reads new posts for the owner, and comments on the pages for insults, which are then hidden on Facebook.
use crate::{Core, fail, fb, list, no_dash, service, why};
use smallweb::*;

const CATEGORIES: [&str; 9] = ["lead", "opportunity", "question", "discussion", "announcement", "complaint", "spam", "rule_violation", "other"];
const INSTRUCTIONS: &str = "I run a web development agency (websites, apps, SaaS). Flag posts where someone needs a website, app, developer or digital help as leads with high priority. Flag spam, scams and posts that break normal group rules. Keep replies short, friendly and helpful, never pushy.";
const RULES: &str = "Hide comments and posts that insult, harass, threaten or use slurs against anyone (the page, staff, other commenters, any group of people), contain heavy swearing aimed at someone, or are obvious scams/spam links. Do NOT hide normal criticism, complaints, bad reviews or questions, even if they are negative or angry, as long as they are not insulting.";
pub const MODEL: &str = "claude-haiku-5-5";

pub fn ready(c: &Core) -> R<bool> {
    Ok(!c.conf("ANTHROPIC_API_KEY")?.is_empty())
}
fn own(c: &Core, k: &str, default: &str) -> R<String> {
    Ok(Some(c.setting(k)?).filter(|v| !v.is_empty()).unwrap_or(default.into()))
}
pub fn instructions(c: &Core) -> R<String> {
    own(c, "ai_instructions", INSTRUCTIONS)
}
pub fn rules(c: &Core) -> R<String> {
    own(c, "mod_rules", RULES)
}
/// auto = hide straight away, review = only flag, off = do nothing.
pub fn mode(c: &Core) -> R<String> {
    own(c, "mod_mode", "auto")
}

fn claude(c: &Core, system: &str, user: &str, max_tokens: i64, seconds: u64) -> R<String> {
    let body = json!({"model": c.conf_or("AI_MODEL", MODEL)?, "max_tokens": max_tokens, "system": system, "messages": [{"role": "user", "content": user}]}).to_string();
    let headers = [("Content-Type", "application/json"), ("x-api-key", &*c.conf("ANTHROPIC_API_KEY")?), ("anthropic-version", "2023-06-01")];
    let (code, body) = http::ask(Ask { method: "POST", url: &service("https://api.anthropic.com/v1/messages"), headers: &headers, body: &body, seconds, public_only: false });
    let v: Value = body.parse().unwrap_or_default();
    if code != 200 || !yes(&v) {
        let msg = s(&v["error"]["message"]);
        return fail(format!("Claude API: {}", if msg.is_empty() { format!("HTTP {code}") } else { msg }));
    }
    Ok(list(&v["content"]).iter().filter(|b| b["type"] == "text").map(|b| s(&b["text"])).collect())
}
/// The JSON between the first `open` and the last `close`; models like to talk around it.
fn json_in(text: &str, open: char, close: char) -> Option<Value> {
    text.get(text.find(open)?..=text.rfind(close)?)?.parse().ok()
}

pub fn review(c: &Core, post: &Value) -> R<()> {
    let system = format!("You review Facebook posts for the owner of a social media dashboard.\nOwner's instructions:\n{}\n\nReply with ONLY a JSON object, no other text:\n\
        {{\"priority\": 1-5 (5 = act now), \"category\": one of {}, \"summary\": \"one sentence\", \"action\": \"what the owner should do, short\", \
        \"reply\": \"a suggested comment, or empty string if none is needed\", \"flags\": [\"short warnings, e.g. scam, off-topic, rude\"]}}\n\
        Write summary, action and reply in the same language as the post. Never use the em dash character.", instructions(c)?, json!(CATEGORIES));
    let place = if post["source"] == "group" { "Facebook group" } else { "Facebook page" };
    let user = format!("{place}: {}\nAuthor: {}\n\nPost:\n{}", s(&post["source_name"]), s(&post["author"]), s(&post["text"]));
    let Some(v) = json_in(&claude(c, &system, &user, 600, 60)?, '{', '}') else { return fail("AI answer was not JSON") };
    let category = CATEGORIES.iter().find(|k| v["category"] == **k).unwrap_or(&"other");
    let flags = match &v["flags"] {
        Value::Array(a) => a.iter().map(|f| no_dash(&s(f))).collect::<Vec<_>>().join(", "),
        f => no_dash(&s(f)),
    };
    let priority = if v["priority"].is_null() { 1 } else { i(&v["priority"]).clamp(1, 5) };
    c.db.run("UPDATE posts SET ai_status='done', ai_priority=?, ai_category=?, ai_summary=?, ai_action=?, ai_reply=?, ai_flags=?, ai_error=NULL WHERE id=?",
        json!([priority, category, no_dash(&s(&v["summary"])), no_dash(&s(&v["action"])), no_dash(&s(&v["reply"])), flags, post["id"]]))?;
    Ok(())
}

/// How many went well, and how many did not.
pub fn review_pending(c: &Core, most: i64) -> R<(i64, i64)> {
    let (mut done, mut failed) = (0, 0);
    if !ready(c)? {
        return Ok((0, 0));
    }
    for post in c.db.all("SELECT * FROM posts WHERE ai_status = 'pending' ORDER BY id DESC LIMIT ?", json!([most]))? {
        let Err(e) = review(c, &post) else {
            done += 1;
            continue;
        };
        failed += 1;
        let e = why(e);
        c.db.run("UPDATE posts SET ai_status='error', ai_error=? WHERE id=?", json!([e, post["id"]]))?;
        c.log("ai", &e)?;
        if e.contains("HTTP 401") || e.contains("credit") {
            break;
        }
    }
    Ok((done, failed))
}

fn keep(c: &Core, kind: &str, page: &Value, item: &Value, parent: &Value) -> R<()> {
    let text = s(&item["message"]).trim().to_string();
    // The page's own words are never moderated.
    if text.is_empty() || item["from"]["id"] == page["id"] {
        return Ok(());
    }
    let hidden = yes(&item["is_hidden"]);
    c.db.run("INSERT INTO moderation(kind, page_id, page_name, ext_id, parent_id, author, text, url, created_at, captured_at, hidden, hidden_by)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(ext_id) DO NOTHING",
        json!([kind, page["id"], page["name"], s(&item["id"]), parent, s(&item["from"]["name"]), php::cut(&text, 4000), s(&item["permalink_url"]), fb::time(&item["created_time"]), now(),
            hidden, if hidden { json!("facebook") } else { Value::Null }]))?;
    Ok(())
}

/// Recent comments and visitor posts on every page.
fn fetch(c: &Core) -> R<()> {
    let fields = "id,message,from{id,name},created_time,permalink_url,is_hidden,comments.limit(100).order(reverse_chronological).filter(stream){id,message,from{id,name},created_time,permalink_url,is_hidden}";
    for page in c.db.all("SELECT * FROM pages WHERE token != ''", json!([]))? {
        for edge in ["/feed", "/visitor_posts"] {
            let r = match fb::call(c, "GET", &format!("/{}{edge}", s(&page["id"])), &[("fields", fields), ("limit", "25"), ("access_token", &s(&page["token"]))]) {
                Ok(r) => r,
                Err(e) => {
                    c.log("mod", &format!("{} {edge}: {}", s(&page["name"]), why(e)))?;
                    continue;
                }
            };
            for post in list(&r["data"]) {
                if edge == "/visitor_posts" {
                    keep(c, "post", &page, post, &Value::Null)?;
                }
                for comment in list(&post["comments"]["data"]) {
                    keep(c, "comment", &page, comment, &post["id"])?;
                }
            }
        }
    }
    Ok(())
}

/// Judges up to 40 waiting items in one question. Gives how many got a verdict.
fn judge(c: &Core) -> R<i64> {
    let items = if ready(c)? { c.db.all("SELECT * FROM moderation WHERE verdict = 'pending' ORDER BY id LIMIT 40", json!([]))? } else { vec![] };
    if items.is_empty() {
        return Ok(0);
    }
    let text: String = items.iter().enumerate().map(|(n, it)| format!("[{n}] ({} on page \"{}\" by {}): {}\n", s(&it["kind"]), s(&it["page_name"]), s(&it["author"]), s(&it["text"]).replace('\n', " "))).collect();
    let system = format!("You moderate comments on Facebook pages for the page owner. Any language.\nRules:\n{}\n\nReply with ONLY a JSON array, one object per item: \
        [{{\"i\": number, \"hide\": true|false, \"severity\": 0-3 (0 = fine, 3 = very abusive), \"reason\": \"max 8 words, English\"}}]", rules(c)?);
    let Some(Value::Array(verdicts)) = json_in(&claude(c, &system, &text, 4000, 90)?, '[', ']') else { return fail("Moderation answer was not JSON") };
    let mut n = 0;
    for v in verdicts {
        let Some(it) = v["i"].as_u64().and_then(|n| items.get(n as usize)) else { continue };
        c.db.run("UPDATE moderation SET verdict = ?, severity = ?, reason = ? WHERE id = ?",
            json!([if yes(&v["hide"]) { "insult" } else { "clean" }, i(&v["severity"]).clamp(0, 3), php::cut(s(&v["reason"]).trim(), 200).replace('\u{2014}', ", "), it["id"]]))?;
        n += 1;
    }
    Ok(n)
}

/// Hides or shows one item on Facebook. Its writer and their friends keep seeing it.
pub fn set_hidden(c: &Core, id: i64, hide: bool, by: &str) -> R<()> {
    let Some(it) = c.db.one("SELECT * FROM moderation WHERE id = ?", json!([id]))? else { return fail("Item not found.") };
    let token = s(&c.db.val("SELECT token FROM pages WHERE id = ?", json!([it["page_id"]]))?);
    if let Err(e) = fb::call(c, "POST", &format!("/{}", s(&it["ext_id"])), &[("is_hidden", if hide { "true" } else { "false" }), ("access_token", &token)]) {
        let e = why(e);
        c.db.run("UPDATE moderation SET error = ? WHERE id = ?", json!([e, id]))?;
        return fail(e);
    }
    let (by, at) = if hide { (json!(by), json!(now())) } else { (Value::Null, Value::Null) };
    c.db.run("UPDATE moderation SET hidden = ?, hidden_by = ?, hidden_at = ?, error = NULL WHERE id = ?", json!([hide, by, at, id]))?;
    Ok(())
}

/// Reads, judges and hides. Gives the number of new verdicts and of hidden items.
pub fn moderate(c: &Core) -> R<(i64, i64)> {
    if mode(c)? == "off" || c.setting("fb_user_token")?.is_empty() {
        return Ok((0, 0));
    }
    fetch(c)?;
    let (mut judged, mut hidden) = (0, 0);
    for _ in 0..5 {
        let n = judge(c)?;
        judged += n;
        if n < 40 {
            break;
        }
    }
    if mode(c)? == "auto" {
        for it in c.db.all("SELECT id FROM moderation WHERE verdict = 'insult' AND hidden = 0 AND error IS NULL", json!([]))? {
            match set_hidden(c, i(&it["id"]), true, "ai") {
                Ok(()) => hidden += 1,
                Err(e) => c.log("mod", &format!("hide failed: {}", why(e)))?,
            }
        }
    }
    c.db.run("DELETE FROM moderation WHERE verdict = 'clean' AND captured_at < datetime('now', '-30 days')", json!([]))?;
    Ok((judged, hidden))
}

#[cfg(test)]
#[test]
fn answers() {
    assert_eq!(json_in("Sure: {\"a\": {\"b\": 1}} ok", '{', '}'), Some(json!({"a": {"b": 1}})));
    assert!(json_in("} {", '{', '}').is_none() && json_in("no", '[', ']').is_none());
}
