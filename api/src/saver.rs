//! "Log in with Facebook" for the Facebook Stories screensaver (github.com/OleOldhoj/facebook-stories-screensaver).
//! The screensaver makes a random session id and opens /screensaver/login?session=..&email=.. in the browser.
//! After Facebook's login the tokens wait here, and the screensaver takes them once from /screensaver/poll.
//! Tokens are never kept: the row is deleted when picked up, and after 15 minutes either way.
//! Only the e-mail address (with the Facebook name) stays, in saver_emails.
use crate::{Cx, fb, go, h, list, why};
use smallweb::*;

/// Read only: list the Pages and read their posts.
pub const SCOPES: &str = "pages_show_list,pages_read_engagement";
pub const STATE: &str = "ss.";

fn session_ok(s: &str) -> bool {
    re!(r"^[a-f0-9]{32}$").is_match(s)
}
fn email_ok(e: &str) -> bool {
    e.len() <= 200 && re!(r"^[^@\s<>]+@[^@\s<>]+\.[^@\s<>]+$").is_match(e)
}

fn page(title: &str, body: &str) -> Resp {
    html(format!(r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{t} | Facebook Stories screensaver</title><link rel="stylesheet" href="/assets/app.css?v=2"><main class="wrap"><div class="card"><h1>{t}</h1>{body}</div></main>"#, t = h(title)))
        .header("cache-control", "no-store")
}

pub fn handle(cx: &mut Cx, path: &str) -> R {
    cx.db.run("DELETE FROM saver_logins WHERE created_at < ?", json!([php::time() - 900]))?;
    match path {
        "/screensaver/login" => login(cx),
        "/screensaver/go" => start(cx),
        "/screensaver/poll" => poll(cx),
        _ => Ok(not_found()),
    }
}

/// Step 1: say what is about to happen. Someone who did not just press "Log in" in their own screensaver stops here.
fn login(cx: &mut Cx) -> R {
    let (session, email) = (cx.req.query("session").to_string(), cx.req.query("email").trim().to_lowercase());
    if !session_ok(&session) || !email_ok(&email) {
        return Ok(page("Something is missing", "<p>Open this page from the screensaver's setup window.</p>").status(400));
    }
    if !fb::ready(cx)? {
        return Ok(page("Not available", "<p>Facebook login is not set up on this server yet.</p>").status(503));
    }
    let ip = cx.req.ip.clone();
    if i(&cx.db.val("SELECT COUNT(*) FROM saver_logins WHERE ip = ?", json!([ip]))?) >= 10 {
        return Ok(page("Too many tries", "<p>Wait a few minutes and try again.</p>").status(429));
    }
    cx.db.run("INSERT INTO saver_logins(session, email, ip, created_at) VALUES(?,?,?,?) ON CONFLICT(session) DO UPDATE SET email=excluded.email, created_at=excluded.created_at, status='pending', payload=''",
        json!([session, email, ip, php::time()]))?;
    Ok(page("Connect the screensaver", &format!(
        r#"<p>The Facebook Stories screensaver on your computer wants to show the newest posts from the Facebook Pages you manage.</p>
<p>It can only <b>read</b> your Pages and their posts. It cannot post, comment or see your friends or messages.</p>
<p><b>Only continue if you just pressed "Log in with Facebook" in the screensaver yourself.</b> If someone sent you this link, close this page.</p>
<p>E-mail: {}</p>
<p><a class="btn" href="/screensaver/go?session={session}">Continue to Facebook</a></p>"#, h(&email))))
}

/// Step 2: off to Facebook. The state carries the session, so the callback can tell this login from the owner's.
fn start(cx: &mut Cx) -> R {
    let session = cx.req.query("session").to_string();
    let known = session_ok(&session) && s(&cx.db.val("SELECT status FROM saver_logins WHERE session = ?", json!([session]))?) == "pending";
    if !known {
        return Ok(page("Login expired", "<p>Go back to the screensaver and press Log in with Facebook again.</p>").status(400));
    }
    go(&fb::login_url_with(cx, &format!("{STATE}{session}"), SCOPES)?)
}

/// Step 3: back from Facebook (routed here from /fb/callback by the state).
pub fn callback(cx: &mut Cx) -> R {
    let session = cx.req.query("state").strip_prefix(STATE).unwrap_or_default().to_string();
    let row = if session_ok(&session) { cx.db.one("SELECT email, status FROM saver_logins WHERE session = ?", json!([session]))? } else { None };
    let Some(row) = row.filter(|r| s(&r["status"]) == "pending") else {
        return Ok(page("Login expired", "<p>Go back to the screensaver and press Log in with Facebook again.</p>").status(400));
    };
    let failed = |cx: &mut Cx, msg: String| -> R {
        cx.db.run("UPDATE saver_logins SET status='error', payload=? WHERE session = ?", json!([msg, session]))?;
        Ok(page("Not connected", &format!("<p>{}</p><p>Go back to the screensaver and try again.</p>", h(&msg))))
    };
    if let Some(e) = cx.req.query.get("error").map(s) {
        let more = cx.req.query("error_description").to_string();
        return failed(cx, format!("Facebook said: {}", if more.is_empty() { e } else { more }));
    }
    let got = match fb::saver_tokens(cx, cx.req.query("code")) {
        Ok(v) => v,
        Err(e) => return failed(cx, why(e)),
    };
    let pages = list(&got["pages"]).len();
    cx.db.run("UPDATE saver_logins SET status='done', payload=? WHERE session = ?", json!([got.to_string(), session]))?;
    cx.db.run("INSERT INTO saver_emails(email, fb_name, pages, first_at, last_at) VALUES(?,?,?,?,?)
        ON CONFLICT(email) DO UPDATE SET fb_name=excluded.fb_name, pages=excluded.pages, last_at=excluded.last_at",
        json!([s(&row["email"]), s(&got["name"]), pages, now(), now()]))?;
    let note = if pages == 0 { "<p>No Pages were found. The screensaver will show your own posts instead, if Facebook allows it.</p>" } else { "" };
    Ok(page("Connected", &format!("<p>Logged in as {} with {pages} Page{}.</p>{note}<p>You can close this tab. The screensaver picks it up in a few seconds.</p>",
        h(&s(&got["name"])), if pages == 1 { "" } else { "s" })))
}

/// The screensaver asks every few seconds. Tokens are handed out once, then deleted.
fn poll(cx: &mut Cx) -> R {
    let session = cx.req.query("session").to_string();
    let out = |v: Value, code: u16| Ok(json_out(&v).status(code).header("cache-control", "no-store"));
    if !session_ok(&session) {
        return out(json!({"status": "error", "message": "bad session"}), 400);
    }
    let Some(row) = cx.db.one("SELECT status, payload FROM saver_logins WHERE session = ?", json!([session]))? else {
        return out(json!({"status": "expired"}), 404);
    };
    match s(&row["status"]).as_str() {
        "pending" => out(json!({"status": "pending"}), 200),
        status => {
            cx.db.run("DELETE FROM saver_logins WHERE session = ?", json!([session]))?;
            if status == "done" {
                let mut v: Value = s(&row["payload"]).parse().unwrap_or_default();
                v["status"] = "done".into();
                out(v, 200)
            } else {
                out(json!({"status": "error", "message": s(&row["payload"])}), 200)
            }
        }
    }
}
