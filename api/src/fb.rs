//! Facebook Graph API: login, pages, their posts, posting. Groups have no API since April 2024; the Chrome plugin reads them.
use crate::{Core, build, fail, list, service, why};
use smallweb::*;

const SCOPES: &str = "pages_show_list,pages_read_engagement,pages_read_user_content,pages_manage_posts,pages_manage_engagement,publish_video";
const WARN_DAYS: i64 = 14;

pub fn needs() -> std::str::Split<'static, char> {
    SCOPES.split(',')
}
pub fn ready(c: &Core) -> R<bool> {
    Ok(!c.conf("FB_APP_ID")?.is_empty() && !c.conf("FB_APP_SECRET")?.is_empty())
}
pub fn version(c: &Core) -> R<String> {
    c.conf_or("FB_GRAPH_VERSION", "v24.0")
}
fn graph(c: &Core) -> R<String> {
    Ok(service(&format!("https://graph.facebook.com/{}", version(c)?)))
}
pub fn redirect_uri(c: &Core) -> String {
    c.env("APP_URL") + "/fb/callback"
}
pub fn login_url(c: &Core, state: &str) -> R<String> {
    login_url_with(c, state, SCOPES)
}
pub fn login_url_with(c: &Core, state: &str, scopes: &str) -> R<String> {
    let fields = [("client_id", c.conf("FB_APP_ID")?), ("redirect_uri", redirect_uri(c)), ("state", state.into()), ("scope", scopes.into()), ("auth_type", "rerequest".into())];
    Ok(format!("https://www.facebook.com/{}/dialog/oauth?{}", version(c)?, build(&fields.each_ref().map(|(k, v)| (*k, v.as_str())))))
}

/// A time from Facebook, as we store it.
pub fn time(v: &Value) -> Value {
    let t = s(v);
    // 2026-12-01T10:00:00+0000: our date reader wants a colon in the zone.
    let t = re!(r"([+-]\d\d)(\d\d)$").replace(&t, "$1:$2");
    php::ts(&t).filter(|_| !t.is_empty()).map_or(Value::Null, |t| date("Y-m-d H:i:s", t).into())
}

pub fn call(c: &Core, method: &str, path: &str, fields: &[(&str, &str)]) -> R<Value> {
    let (base, fields) = (graph(c)? + path, build(fields));
    let (code, body) = if method == "GET" {
        let url = if fields.is_empty() { base } else { format!("{base}{}{fields}", if base.contains('?') { '&' } else { '?' }) };
        http::get(&url, 30)
    } else {
        http::ask(Ask { method, url: &base, headers: &[("Content-Type", "application/x-www-form-urlencoded")], body: &fields, seconds: 30, public_only: false })
    };
    if code == 0 {
        return fail("HTTP error: Facebook did not answer");
    }
    let v: Value = body.parse().unwrap_or_default();
    if !yes(&v) || !v["error"].is_null() {
        let msg = s(&v["error"]["message"]);
        return fail(format!("Facebook: {}", if msg.is_empty() { format!("HTTP {code}") } else { msg }));
    }
    Ok(v)
}

fn long_lived(c: &Core, token: &str) -> R<String> {
    let v = call(c, "GET", "/oauth/access_token", &[("grant_type", "fb_exchange_token"), ("client_id", &c.conf("FB_APP_ID")?), ("client_secret", &c.conf("FB_APP_SECRET")?), ("fb_exchange_token", token)])?;
    Ok(s(&v["access_token"]))
}
fn keep_user(c: &Core, token: &str, name: &Value) -> R<usize> {
    c.set("fb_user_token", token.into())?;
    c.set("fb_user_name", s(name).into())?;
    c.set("fb_connected_at", now().into())?;
    sync_pages(c)
}

/// Back from Facebook's login window: a code becomes a long-lived token, and that gives the pages.
pub fn callback(c: &Core, code: &str) -> R<usize> {
    let short = call(c, "GET", "/oauth/access_token", &[("client_id", &c.conf("FB_APP_ID")?), ("client_secret", &c.conf("FB_APP_SECRET")?), ("redirect_uri", &redirect_uri(c)), ("code", code)])?;
    let long = long_lived(c, &s(&short["access_token"]))?;
    let me = call(c, "GET", "/me", &[("fields", "id,name"), ("access_token", &long)])?;
    keep_user(c, &long, &me["name"])
}

/// For the screensaver (saver.rs): the same code exchange, but nothing is saved as the owner's.
/// Page tokens from a long-lived user token do not expire.
pub fn saver_tokens(c: &Core, code: &str) -> R<Value> {
    let short = call(c, "GET", "/oauth/access_token", &[("client_id", &c.conf("FB_APP_ID")?), ("client_secret", &c.conf("FB_APP_SECRET")?), ("redirect_uri", &redirect_uri(c)), ("code", code)])?;
    let long = long_lived(c, &s(&short["access_token"]))?;
    let me = call(c, "GET", "/me", &[("fields", "id,name"), ("access_token", &long)])?;
    let r = call(c, "GET", "/me/accounts", &[("fields", "id,name,access_token"), ("limit", "100"), ("access_token", &long)])?;
    let pages: Vec<Value> = list(&r["data"]).iter().map(|p| json!({"id": s(&p["id"]), "name": s(&p["name"]), "token": s(&p["access_token"])})).collect();
    Ok(json!({"name": s(&me["name"]), "user_token": long, "pages": pages}))
}

/// These brands never belong here. Matched without case, spaces and signs; hndvrker is håndværker in a punycode address.
const BLOCKED: [&str; 4] = ["haandvaerker", "hndvrker", "prisberegning", "minbolig"];

fn blocked(p: &Value) -> bool {
    ["name", "username", "website"].iter().any(|k| {
        let t = s(&p[*k]).to_lowercase().replace("a\u{30a}", "aa").replace('å', "aa").replace('æ', "ae");
        let t: String = t.chars().filter(|c| c.is_alphanumeric()).collect();
        BLOCKED.iter().any(|b| t.contains(b))
    })
}

/// False = the Page is on the exclude list and nothing was stored.
fn save_page(c: &Core, p: &Value, can_post: bool, tasks: Option<&str>, token: &str) -> R<bool> {
    let id = s(&p["id"]);
    if blocked(p) {
        // schema.sql: the insert also drops what an earlier sync stored.
        c.db.run("INSERT INTO excluded_pages(id, note) VALUES(?, ?) ON CONFLICT(id) DO NOTHING", json!([id, s(&p["name"])]))?;
    }
    if c.db.one("SELECT 1 FROM excluded_pages WHERE id = ?", json!([id]))?.is_some() {
        return Ok(false);
    }
    let link = if p["link"].is_null() { format!("https://www.facebook.com/{}", s(&p["id"])) } else { s(&p["link"]) };
    // A page token says nothing about the tasks: known ones stay.
    let more = if tasks.is_some() { "tasks=excluded.tasks," } else { "" };
    c.db.run(&format!("INSERT INTO pages(id, name, category, link, picture, can_post, tasks, token, fan_count, updated_at)
        VALUES(?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name, category=excluded.category,
        link=excluded.link, picture=excluded.picture, can_post=excluded.can_post, {more}
        token=excluded.token, fan_count=excluded.fan_count, updated_at=excluded.updated_at"),
        json!([s(&p["id"]), s(&p["name"]), s(&p["category"]), link, s(&p["picture"]["data"]["url"]), can_post, tasks.unwrap_or("CREATE_CONTENT"), token, p["fan_count"], now()]))?;
    Ok(true)
}

/// A pasted token: ask Facebook whose it is, then keep it as user or page token.
pub fn use_token(c: &Core, token: &str) -> R<String> {
    let me = call(c, "GET", "/me", &[("fields", "id,name"), ("access_token", token)])?;
    let about = debug(c, token)?;
    let kind = Some(s(&about["type"])).filter(|k| !k.is_empty()).unwrap_or("USER".into());
    let (mut token, mut ends, mut warn) = (token.to_string(), i(&about["expires_at"]), String::new());
    if kind == "USER" && ends != 0 && ready(c)? {
        // Tokens from the Graph Explorer die within the hour; system user tokens (0) never do.
        match long_lived(c, &token) {
            Ok(t) => (token, ends) = (t, php::time() + 60 * 86400),
            // Usually made for another app.
            Err(e) => warn = format!(" WARNING: could not make it long-lived ({}). Generate it with app {} selected.", why(e), c.conf("FB_APP_ID")?),
        }
    }
    let or = |v: &Value| if v.is_null() { "?".into() } else { s(v) };
    let scopes: Vec<String> = list(&about["scopes"]).iter().map(s).collect();
    let who = format!("{} {} (id {}){}, expires {}{}", if kind == "PAGE" { "Page" } else { "User" }, or(&me["name"]), or(&me["id"]),
        if about["application"].is_null() { String::new() } else { format!(", app {}", s(&about["application"])) },
        if ends == 0 { "never".into() } else { date("Y-m-d H:i", ends) + " UTC" },
        if scopes.is_empty() { String::new() } else { format!(", scopes: {}", scopes.join(", ")) });
    if kind == "PAGE" {
        let p = call(c, "GET", "/me", &[("fields", "id,name,username,website,category,link,tasks,fan_count,picture{url}"), ("access_token", &token)])?;
        if !save_page(c, &p, true, None, &token)? {
            return fail("This Page is on the exclude list. Nothing was saved.");
        }
        return Ok(format!("{who}. Saved as a page token."));
    }
    let n = keep_user(c, &token, &me["name"])?;
    let page = s(&c.db.val("SELECT token FROM pages WHERE token != '' LIMIT 1", json!([]))?);
    if !page.is_empty() && i(&debug(c, &page)?["expires_at"]) != 0 {
        warn += " WARNING: the Page tokens still expire, so posting will stop then. Use a system user token with expiration Never.";
    }
    Ok(format!("{who}. Saved as your user token, {n} pages found.{warn}"))
}

/// Page tokens fetched with a long-lived user token do not expire.
pub fn sync_pages(c: &Core) -> R<usize> {
    let token = c.setting("fb_user_token")?;
    if token.is_empty() {
        return Ok(0);
    }
    let mut seen: Vec<Value> = vec![];
    let mut r = call(c, "GET", "/me/accounts", &[("fields", "id,name,username,website,category,link,tasks,access_token,fan_count,picture{url}"), ("limit", "100"), ("access_token", &token)])?;
    loop {
        for p in list(&r["data"]) {
            let tasks: Vec<String> = list(&p["tasks"]).iter().map(s).collect();
            if save_page(c, p, tasks.iter().any(|t| t == "CREATE_CONTENT"), Some(&tasks.join(",")), &s(&p["access_token"]))? {
                seen.push(s(&p["id"]).into());
            }
        }
        let next = s(&r["paging"]["next"]);
        let Some(next) = next.strip_prefix(&graph(c)?) else { break };
        r = call(c, "GET", next, &[])?;
    }
    // Pages you no longer manage drop off the list.
    if !seen.is_empty() {
        c.db.run("DELETE FROM pages WHERE id NOT IN (SELECT value FROM json_each(?))", json!([Value::Array(seen.clone()).to_string()]))?;
    }
    Ok(seen.len())
}

/// The latest posts on every page, own and visitors'. Gives the number of new ones.
pub fn sync_page_posts(c: &Core) -> R<i64> {
    let mut added = 0;
    for page in c.db.all("SELECT * FROM pages WHERE token != ''", json!([]))? {
        for edge in ["/feed", "/visitor_posts"] {
            let r = match call(c, "GET", &format!("/{}{edge}", s(&page["id"])), &[("fields", "id,message,story,created_time,permalink_url,from{name}"), ("limit", "25"), ("access_token", &s(&page["token"]))]) {
                Ok(r) => r,
                Err(e) => {
                    if edge == "/feed" {
                        c.log("fb", &format!("{}: {}", s(&page["name"]), why(e)))?;
                    }
                    continue;
                }
            };
            for p in list(&r["data"]) {
                let text = s(if p["message"].is_null() { &p["story"] } else { &p["message"] });
                if text.is_empty() {
                    continue;
                }
                let from = if p["from"]["name"].is_null() { &page["name"] } else { &p["from"]["name"] };
                added += save_post(c, "page", &s(&page["id"]), &s(&page["name"]), &s(&p["id"]), &s(from), &text, &s(&p["permalink_url"]), time(&p["created_time"]))?;
            }
        }
    }
    Ok(added)
}

pub fn publish(c: &Core, page: &str, message: &str, link: &str) -> R<String> {
    let token = s(&c.db.val("SELECT token FROM pages WHERE id = ? AND can_post = 1", json!([page]))?);
    if token.is_empty() {
        return fail("You cannot post on that page.");
    }
    let mut fields = vec![("message", message), ("access_token", token.as_str())];
    if !link.is_empty() {
        fields.push(("link", link));
    }
    Ok(s(&call(c, "POST", &format!("/{page}/feed"), &fields)?["id"]))
}

/// Keeps a post once; 1 when it was new. A longer text of a known post replaces the short one.
#[allow(clippy::too_many_arguments)]
pub fn save_post(c: &Core, source: &str, source_id: &str, source_name: &str, ext: &str, author: &str, text: &str, url: &str, posted: Value) -> R<i64> {
    let known = c.db.one("SELECT 1 FROM posts WHERE source = ? AND ext_id = ?", json!([source, ext]))?.is_some();
    c.db.run("INSERT INTO posts(source, source_id, source_name, ext_id, author, text, url, posted_at, captured_at)
        VALUES(?,?,?,?,?,?,?,?,?) ON CONFLICT(source, ext_id) DO UPDATE SET
        text = CASE WHEN length(excluded.text) > length(posts.text) THEN excluded.text ELSE posts.text END,
        url = COALESCE(NULLIF(posts.url, ''), excluded.url)", json!([source, source_id, source_name, ext, author, php::cut(text, 8000), url, posted, now()]))?;
    Ok(i64::from(!known))
}

/// What Facebook says about a token. Asked with the app's own token, so it also answers for a dead one.
fn debug(c: &Core, token: &str) -> R<Value> {
    let app = if ready(c)? { format!("{}|{}", c.conf("FB_APP_ID")?, c.conf("FB_APP_SECRET")?) } else { token.into() };
    Ok(call(c, "GET", "/debug_token", &[("input_token", token), ("access_token", &app)])?["data"].take())
}

/// The connection as it is now, also kept as setting fb_status. Posting uses the page tokens, so they decide.
pub fn status(c: &Core) -> R<Value> {
    let zulu = |t: i64| date("c", t);
    let ends_at = |v: &Value| if i(v) != 0 { zulu(i(v)) } else { "never".into() };
    let user = c.setting("fb_user_token")?;
    let name = c.db.val("SELECT v FROM settings WHERE k = 'fb_user_name'", json!([]))?;
    let mut st = json!({"checked_at": zulu(php::time()), "connected": false, "user": name, "type": null, "expires": null, "permanent": false, "missing_scopes": [],
        "pages": 0, "pages_can_post": 0, "error": null, "expires_in_days": null, "warning": null});
    if user.is_empty() {
        st["error"] = "no token saved".into();
    } else {
        match debug(c, &user) {
            Ok(d) => {
                st["type"] = d["type"].clone();
                st["user_expires"] = ends_at(&d["expires_at"]).into();
                st["missing_scopes"] = needs().filter(|n| !list(&d["scopes"]).iter().any(|s| s == n)).collect();
                if !yes(&d["is_valid"]) {
                    st["user_error"] = or(&d["error"]["message"], "user token no longer valid");
                }
            }
            Err(e) => st["user_error"] = why(e).into(),
        }
    }
    let pages = c.db.all("SELECT name, can_post, token FROM pages WHERE token != ''", json!([]))?;
    st["pages"] = pages.len().into();
    let mut ends: Vec<(i64, &str)> = vec![];
    if let Some(first) = pages.first() {
        // They come from the same user at the same moment: one check is enough.
        match debug(c, &s(&first["token"])) {
            Ok(p) => {
                let (ok, end, access) = (yes(&p["is_valid"]), i(&p["expires_at"]), i(&p["data_access_expires_at"]));
                st["connected"] = ok.into();
                st["expires"] = ends_at(&p["expires_at"]).into();
                st["permanent"] = (ok && end == 0).into();
                if access != 0 {
                    st["data_access_expires"] = zulu(access).into();
                    ends.push((access, "Facebook data access expires (log in to Facebook / reconnect)"));
                }
                if end != 0 {
                    ends.push((end, "the Page tokens expire"));
                }
                if !ok {
                    st["error"] = format!("page tokens rejected: {}", s(&or(&p["error"]["message"], "not valid"))).into();
                }
            }
            Err(e) => st["error"] = format!("page tokens rejected: {}", why(e)).into(),
        }
    } else if st["error"].is_null() {
        st["error"] = or(&st["user_error"], "no pages saved");
    }
    if let Some((t, what)) = ends.into_iter().min_by_key(|e| e.0).filter(|_| yes(&st["connected"])) {
        let left = t - php::time();
        let days = left.div_euclid(86400);
        st["expires_in_days"] = days.into();
        if left < WARN_DAYS * 86400 {
            st["warning"] = format!("Facebook stops posting in {} days ({}): {what}. Save a never-expiring system user token.", days.max(0), date("Y-m-d", t)).into();
        }
    }
    if yes(&st["connected"]) {
        st["pages_can_post"] = pages.iter().filter(|p| yes(&p["can_post"])).count().into();
    }
    st["page_names"] = pages.iter().map(|p| p["name"].clone()).collect();
    c.set("fb_status", st.to_string().into())?;
    Ok(st)
}
fn or(v: &Value, other: &str) -> Value {
    if v.is_null() { other.into() } else { v.clone() }
}

#[cfg(test)]
#[test]
fn excluded_brands() {
    let db = Db::open(":memory:").unwrap();
    db.0.execute_batch(include_str!("schema.sql")).unwrap();
    let c = Core { db, folder: String::new(), env: Config::load("/dev/null") };
    let save = |id: &str, p: Value| {
        let mut p = p;
        p["id"] = id.into();
        save_page(&c, &p, true, None, "tok").unwrap()
    };
    let bad = [json!({"name": "Håndværker.dk"}), json!({"name": "HAANDVAERKER"}), json!({"name": "Ha\u{30a}ndværker tips"}), json!({"name": "x", "username": "haandvaerkerdk"}),
        json!({"name": "x", "website": "https://www.xn--hndvrker-9zan.dk/"}), json!({"name": "Prisberegning"}), json!({"name": "Min Bolig"}), json!({"name": "x", "website": "https://MinBolig.dk"})];
    for (n, p) in bad.iter().enumerate() {
        assert!(!save(&format!("b{n}"), p.clone()), "{p}");
    }
    assert!(save("ok", json!({"name": "Mylifeos.dk", "website": "https://mylifeos.dk/"})) && save("later", json!({"name": "Fine"})));
    // Renamed to a blocked brand: the stored row goes. Renamed back: it stays blocked.
    assert!(!save("later", json!({"name": "minbolig"})) && !save("later", json!({"name": "Fine"})));
    let ids = |q: &str| c.db.all(q, json!([])).unwrap().iter().map(|r| s(&r["id"])).collect::<Vec<_>>();
    assert_eq!(ids("SELECT id FROM pages"), ["ok"]);
    assert_eq!(ids("SELECT id FROM excluded_pages").len(), bad.len() + 1);
}
