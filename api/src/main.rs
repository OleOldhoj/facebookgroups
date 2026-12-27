//! Group Dashboard (groupdash.fullstackpartner.com) and Group Stats (groupstats.fullstackpartner.com): one program, the host decides.
//!   fbgroups        the websites, the API of the Chrome plugin and of fullstackpartner.com/account/lacking
//!   fbgroups cron   every 5 minutes (/etc/cron.d/fbgroups): moderation and the next video; every 15: pages, posts, AI review
mod ai;
mod fb;
mod logs;
mod saver;
mod stats;
mod videos;
mod views;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use sha1::{Digest, Sha1};
use smallweb::*;
pub use php::esc as h;

const ROOT: &str = "/var/www/facebookgroups";

/// Settings and data; everything the cron job needs too.
pub struct Core {
    pub db: Db,
    env: Config,
    pub folder: String,
}
/// One visit.
pub struct Cx<'a> {
    pub core: Core,
    pub req: &'a mut Req,
    pub stats_host: bool,
    pub admin: bool,
}
impl std::ops::Deref for Cx<'_> {
    type Target = Core;
    fn deref(&self) -> &Core {
        &self.core
    }
}

pub fn fail<T>(why: impl Into<String>) -> R<T> {
    Err(Stop::Broke(why.into()))
}
/// What went wrong, for the log and the owner.
pub fn why(e: Stop) -> String {
    match e {
        Stop::Broke(e) => e,
        Stop::With(_) => "stopped".into(),
    }
}
pub fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
/// Our texts never have a long dash.
pub fn no_dash(t: &str) -> String {
    t.replace('\u{2014}', ", ").trim().into()
}
/// urlencode()
pub fn enc(t: &str) -> String {
    const SAFE: AsciiSet = NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.');
    utf8_percent_encode(t, &SAFE).to_string().replace("%20", "+")
}
/// rawurlencode()
pub fn raw(t: &str) -> String {
    const SAFE: AsciiSet = NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
    utf8_percent_encode(t, &SAFE).to_string()
}
pub fn build(fields: &[(&str, &str)]) -> String {
    fields.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&")
}
pub fn ago(utc: &str) -> String {
    if utc.is_empty() {
        return String::new();
    }
    match php::time() - php::ts(utc).unwrap_or(0) {
        d if d < 60 => "just now".into(),
        d if d < 3600 => format!("{} min ago", d / 60),
        d if d < 86400 => format!("{} h ago", d / 3600),
        d => format!("{} d ago", d / 86400),
    }
}
/// Address of an outside service; tests point FAKE at their own stand-in.
pub fn service(url: &str) -> String {
    std::env::var("FAKE").map_or_else(|_| url.into(), |f| url.replacen("https:/", &f, 1))
}

impl Core {
    fn open() -> R<Self> {
        let folder = data("/var/lib/fbgroups");
        let db = Db::open(&format!("{folder}/app.sqlite"))?;
        db.0.execute_batch(include_str!("schema.sql"))?;
        Ok(Self { db, folder, env: Config::load(&format!("{ROOT}/env.php")) })
    }
    pub fn env(&self, k: &str) -> String {
        self.env.get(k)
    }
    pub fn setting(&self, k: &str) -> R<String> {
        Ok(s(&self.db.val("SELECT v FROM settings WHERE k = ?", json!([k]))?))
    }
    pub fn set(&self, k: &str, v: Value) -> R<()> {
        self.db.run("INSERT INTO settings(k, v) VALUES(?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v", json!([k, v]))?;
        Ok(())
    }
    /// env.php wins, then the Settings page.
    pub fn conf(&self, k: &str) -> R<String> {
        let v = self.env(k);
        if v.is_empty() { self.setting(k) } else { Ok(v) }
    }
    pub fn conf_or(&self, k: &str, default: &str) -> R<String> {
        Ok(Some(self.conf(k)?).filter(|v| !v.is_empty()).unwrap_or(default.into()))
    }
    pub fn log(&self, kind: &str, msg: &str) -> R<()> {
        self.db.run("INSERT INTO log(at, kind, msg) VALUES(?, ?, ?)", json!([now(), kind, php::cut(msg, 2000)]))?;
        self.db.run("DELETE FROM log WHERE id NOT IN (SELECT id FROM log ORDER BY id DESC LIMIT 500)", json!([]))?;
        Ok(())
    }
}

impl Cx<'_> {
    pub fn flash(&mut self, msg: impl Into<String>) {
        self.req.sess.insert("flash".into(), Value::String(msg.into()));
    }
    pub fn take_flash(&mut self) -> String {
        s(&self.req.take_flash())
    }
    pub fn hidden(&mut self) -> String {
        format!(r#"<input type="hidden" name="csrf" value="{}"><input type="hidden" name="back" value="{}">"#, self.req.csrf(), h(&self.req.uri))
    }
    fn back(&self, or: &str) -> R {
        go(if self.req.post.contains_key("back") { self.req.post("back") } else { or })
    }
    /// At most 10 wrong tries per address in 15 minutes.
    fn login(&mut self, email: &str, password: &str) -> R<bool> {
        let (ip, t) = (self.req.ip.clone(), php::time());
        self.db.run("DELETE FROM login_attempts WHERE at < ?", json!([t - 900]))?;
        if i(&self.db.val("SELECT COUNT(*) FROM login_attempts WHERE ip = ?", json!([ip]))?) >= 10 {
            return Ok(false);
        }
        if !email.eq_ignore_ascii_case(&self.env("ADMIN_EMAIL")) || !php::password_verify(password, &self.env("ADMIN_PASSWORD_HASH")) {
            self.db.run("INSERT INTO login_attempts(ip, at) VALUES(?, ?)", json!([ip, t]))?;
            return Ok(false);
        }
        self.req.renew();
        self.req.sess.insert("admin".into(), true.into());
        Ok(true)
    }
}

/// Only our own pages, and Facebook's login window.
fn go(to: &str) -> R {
    let own = to.starts_with('/') && !to.starts_with("//") && !to.starts_with("/\\");
    Ok(redirect(if own || to.starts_with("https://www.facebook.com/") { to } else { "/" }))
}

fn handle(_: &(), req: &mut Req) -> R {
    let host = req.header("host").to_lowercase();
    let admin = req.sess.get("admin").is_some_and(yes);
    let mut cx = Cx { core: Core::open()?, stats_host: host.starts_with("groupstats.") || host.starts_with("facebookstats."), admin, req };
    let path = match cx.req.path.trim_end_matches('/') {
        "" => "/".to_string(),
        p => p.to_string(),
    };
    if path.starts_with("/api/fb/") {
        return fb_api(&cx, &path);
    }
    if path == "/api/log" {
        return logs::receive(&cx);
    }
    if path.starts_with("/api/") {
        return plugin_api(&cx, &path);
    }
    if path == "/privacy" {
        return Ok(views::privacy(&cx));
    }
    if path == "/login" {
        let given = |k: &str| cx.req.post.get(k).or(cx.req.query.get(k)).map(s);
        // The password leaves the address bar at once.
        if let (Some(email), Some(pw)) = (given("login"), given("password")) {
            if cx.login(&email, &pw)? {
                let next = cx.req.query("next");
                return go(if re!(r"^/[\w/\-]*$").is_match(next) { next } else { "/" });
            }
            cx.flash("Wrong email or password.");
            return go("/login");
        }
        return Ok(views::login(&mut cx));
    }
    if path.starts_with("/screensaver/") {
        return saver::handle(&mut cx, &path);
    }
    if path == "/fb/callback" && cx.req.query("state").starts_with(saver::STATE) {
        return saver::callback(&mut cx);
    }
    if path == "/logout" {
        cx.req.sess.clear();
        return go("/login");
    }
    if cx.stats_host || path == "/stats" || path.starts_with("/stats/") {
        let sub = if cx.stats_host { path.as_str() } else { path.strip_prefix("/stats").filter(|p| !p.is_empty()).unwrap_or("/") };
        if sub == "/" || sub == "/demo" {
            let data = if cx.admin && sub != "/demo" { stats::real(&cx)? } else { stats::demo() };
            return stats::overview(&mut cx, data);
        }
        let one = re!(r"^/(group|page)/([\w.:%\-]+)$").captures(sub).map(|m| (m[1].to_string(), m[2].to_string()));
        if let Some((kind, id)) = one.filter(|(kind, id)| kind == "page" || !id.contains([':', '%'])) {
            let group = kind == "group";
            let id = if group { id } else { percent_decode_str(&id).decode_utf8_lossy().into_owned() };
            let data = match () {
                _ if id.starts_with(if group { "demo-" } else { "demo-page-" }) => stats::demo(),
                _ if cx.admin => stats::real(&cx)?,
                _ => return go("/login"),
            };
            return if group { stats::group(&mut cx, &id, data) } else { stats::page(&mut cx, &id, data) };
        }
        if sub == "/plugin/token" {
            // The installed plugin picks up the owner's key here.
            let out = if cx.admin { json_out(&json!({"token": cx.env("EXTENSION_TOKEN")})) } else { json_out(&json!({"error": "log in"})).status(401) };
            return Ok(out.header("cache-control", "no-store"));
        }
        if cx.stats_host && !cx.admin {
            return go("/");
        }
    }
    if !cx.admin {
        return go("/login");
    }
    if cx.req.is_post() && !cx.req.csrf_ok(cx.req.post("csrf")) {
        return Ok(html("Form expired, go back and try again.").status(400));
    }
    match owner(&mut cx, &path) {
        Err(Stop::Broke(e)) => {
            cx.log("error", &e)?;
            cx.flash(e);
            if cx.req.is_post() { cx.back("/") } else { go("/settings") }
        }
        r => r,
    }
}

fn owner(cx: &mut Cx, path: &str) -> R {
    let id = php::int(cx.req.post("id"));
    match (cx.req.method.as_str(), path) {
        ("GET", "/") => views::posts(cx, true),
        ("GET", "/all") => views::posts(cx, false),
        ("GET", "/pages") => views::pages(cx),
        ("GET", "/groups") => views::groups(cx),
        ("GET", "/settings") => views::settings(cx),
        ("GET", "/moderation") => views::moderation(cx),
        ("GET", "/videos") => videos::view(cx),
        ("GET", "/logs") => logs::view(cx),
        ("GET", "/extension.zip") => plugin_zip(cx),
        ("POST", "/videos/settings") => {
            let (page, gap, run) = (cx.req.post("vid_page"), php::int(cx.req.post("vid_gap")), cx.req.post("run"));
            if !page.is_empty() {
                cx.set("vid_page", page.into())?;
            }
            if gap != 0 {
                cx.set("vid_gap", gap.max(5).to_string().into())?;
            }
            if run == "0" || run == "1" {
                cx.set("vid_running", run.into())?;
            }
            let on = cx.setting("vid_running")? == "1";
            cx.flash(if on { "Uploading is on. The first video goes out within 5 minutes." } else { "Saved. Uploading is stopped." });
            go("/videos")
        }
        ("POST", "/videos/save") => {
            let status = cx.req.post("status");
            let skipped = status == "skipped";
            let status = if skipped || status == "queued" { json!(status) } else { Value::Null };
            cx.db.run("UPDATE videos SET title = ?, description = ?, status = COALESCE(?, status), error = CASE WHEN ? IS NULL THEN error ELSE NULL END
                WHERE id = ? AND status NOT IN ('done', 'uploading')", json!([no_dash(cx.req.post("title")), no_dash(cx.req.post("description")), status, status, id]))?;
            if yes(&json!(cx.req.post("now"))) {
                if cx.setting("vid_page")?.is_empty() {
                    return fail("Choose a page first.");
                }
                let video = || cx.db.one("SELECT * FROM videos WHERE id = ?", json!([id]));
                let Some(v) = video()? else { return fail("That video is gone.") };
                // The original sent a finished video again when its form was still open in another window.
                if v["status"] != "done" && v["status"] != "uploading" {
                    videos::upload(cx, &v)?;
                }
                let v = video()?.unwrap_or_default();
                cx.flash(if v["status"] == "done" { "Uploaded to Facebook.".into() } else { format!("Upload failed: {}", s(&v["error"])) });
            } else {
                cx.flash(if skipped { "Skipped." } else { "Saved." });
            }
            cx.back("/videos")
        }
        ("POST", "/videos/queue-all") => {
            cx.db.run("UPDATE videos SET status = 'queued' WHERE status = 'new'", json!([]))?;
            cx.flash("All queued.");
            go("/videos")
        }
        ("POST", "/posts/seen") => {
            if id != 0 {
                cx.db.run("UPDATE posts SET seen = 1 WHERE id = ?", json!([id]))?;
            } else {
                cx.db.run("UPDATE posts SET seen = 1 WHERE seen = 0", json!([]))?;
                cx.flash("All marked as seen.");
            }
            cx.back("/")
        }
        ("POST", "/posts/review") => {
            cx.db.run("UPDATE posts SET ai_status = 'pending' WHERE id = ?", json!([id]))?;
            if let Some(p) = cx.db.one("SELECT * FROM posts WHERE id = ?", json!([id]))? {
                ai::review(cx, &p)?;
            }
            cx.back("/")
        }
        ("POST", "/sync") => {
            let mut msg = vec![];
            if !cx.setting("fb_user_token")?.is_empty() {
                msg.push(format!("{} pages", fb::sync_pages(cx)?));
                msg.push(format!("{} new page posts", fb::sync_page_posts(cx)?));
            }
            let (done, failed) = ai::review_pending(cx, 40)?;
            msg.push(format!("{done} reviewed by AI{}", if failed > 0 { format!(", {failed} failed (see Settings, Log)") } else { String::new() }));
            cx.flash(format!("Synced: {}.", msg.join(", ")));
            cx.back("/")
        }
        ("POST", "/moderation/run") => {
            let (n, hid) = ai::moderate(cx)?;
            cx.flash(format!("Checked {n} new comments, hid {hid}."));
            go("/moderation")
        }
        ("POST", "/moderation/hide") => {
            ai::set_hidden(cx, id, true, "owner")?;
            cx.flash("Hidden on Facebook.");
            cx.back("/moderation")
        }
        ("POST", "/moderation/unhide") => {
            ai::set_hidden(cx, id, false, "owner")?;
            // The owner overruled the AI: it never hides this one again.
            cx.db.run("UPDATE moderation SET verdict = 'approved' WHERE id = ?", json!([id]))?;
            cx.flash("Visible again on Facebook.");
            cx.back("/moderation")
        }
        ("POST", "/moderation/settings") => {
            let mode = cx.req.post("mod_mode");
            if ["auto", "review", "off"].contains(&mode) {
                cx.set("mod_mode", mode.into())?;
            }
            if cx.req.post.contains_key("mod_rules") {
                cx.set("mod_rules", or_null(&no_dash(cx.req.post("mod_rules"))))?;
            }
            cx.flash("Moderation settings saved.");
            go("/moderation")
        }
        ("POST", "/pages/post") => {
            let id = fb::publish(cx, cx.req.post("page_id"), cx.req.post("message").trim(), cx.req.post("link").trim())?;
            cx.flash(format!("Posted. Post id {id}."));
            go("/pages")
        }
        ("GET", "/fb/connect") => {
            if !fb::ready(cx)? {
                cx.flash("Add your Facebook App ID and secret first.");
                return go("/settings");
            }
            let state = php::token(12);
            cx.req.sess.insert("fb_state".into(), state.clone().into());
            go(&fb::login_url(cx, &state)?)
        }
        ("GET", "/fb/callback") => {
            if let Some(e) = cx.req.query.get("error").map(s) {
                let more = cx.req.query("error_description");
                let e = if more.is_empty() { e } else { more.into() };
                cx.flash(format!("Facebook said: {e}"));
                return go("/settings");
            }
            let state = cx.req.sess.get("fb_state").map(s).unwrap_or_default();
            if state.is_empty() || !php::hash_equals(&state, cx.req.query("state")) {
                cx.flash("Login expired, try again.");
                return go("/settings");
            }
            let n = fb::callback(cx, cx.req.query("code"))?;
            let new = fb::sync_page_posts(cx)?;
            cx.flash(format!("Facebook connected: {n} pages found, {new} posts loaded."));
            go("/pages")
        }
        ("POST", "/fb/token") => {
            let msg = fb::use_token(cx, cx.req.post("token").trim()).unwrap_or_else(|e| format!("Token rejected. {}", why(e)));
            cx.flash(msg);
            go("/settings#facebook")
        }
        ("POST", "/fb/disconnect") => {
            for k in ["fb_user_token", "fb_user_name", "fb_connected_at"] {
                cx.set(k, Value::Null)?;
            }
            cx.db.run("DELETE FROM pages", json!([]))?;
            cx.flash("Facebook disconnected.");
            go("/settings")
        }
        ("POST", "/settings") => {
            for k in ["FB_APP_ID", "FB_APP_SECRET", "ANTHROPIC_API_KEY"] {
                let v = cx.req.post(k).trim();
                if !v.is_empty() {
                    cx.set(k, v.into())?; // blank keeps the saved value
                }
            }
            if cx.req.post.contains_key("CHROME_STORE_URL") {
                let u = cx.req.post("CHROME_STORE_URL").trim();
                if u.is_empty() || re!(r"^https://chrome(webstore)?\.google\.com/").is_match(u) {
                    cx.set("CHROME_STORE_URL", or_null(u))?;
                }
            }
            if cx.req.post.contains_key("AI_MODEL") {
                cx.set("AI_MODEL", or_null(cx.req.post("AI_MODEL").trim()))?;
            }
            if cx.req.post.contains_key("ai_instructions") {
                cx.set("ai_instructions", or_null(&no_dash(cx.req.post("ai_instructions"))))?;
            }
            cx.flash("Settings saved.");
            go("/settings")
        }
        _ => Ok(views::layout(cx, "Not found", "", r#"<div class="empty">Page not found.</div>"#)?.status(404)),
    }
}

fn allowed(cx: &Cx, key: &str) -> bool {
    let key = cx.env(key);
    !key.is_empty() && php::hash_equals(&format!("Bearer {key}"), cx.req.header("authorization"))
}
fn json_error(status: u16, why: &str) -> R {
    Ok(json_out(&json!({"error": why})).status(status))
}

/// For fullstackpartner.com/account/lacking, with its own key.
fn fb_api(cx: &Cx, path: &str) -> R {
    if !allowed(cx, "FB_API_TOKEN") {
        return json_error(401, "bad token");
    }
    match (cx.req.method.as_str(), path) {
        ("GET", "/api/fb/status") => {
            let saved: Value = cx.setting("fb_status")?.parse().unwrap_or_default();
            Ok(json_out(&if cx.req.query.contains_key("live") || !yes(&saved) { fb::status(cx)? } else { saved }))
        }
        ("POST", "/api/fb/token") => {
            let token = cx.req.json().get("token").map(s).unwrap_or_default();
            let (ok, msg) = match fb::use_token(cx, token.trim()) {
                Ok(m) => (true, m),
                Err(e) => (false, format!("Token rejected. {}", why(e))),
            };
            Ok(json_out(&json!({"ok": ok, "message": msg, "status": fb::status(cx)?})))
        }
        _ => json_error(404, "not found"),
    }
}

/// "id:123" (a number) or a Facebook user name in small letters, else nothing.
fn page_id(v: &Value) -> Option<String> {
    let id = s(v).trim().to_ascii_lowercase();
    re!(r"^(id:[0-9]{1,25}|[a-z0-9_.\-]{3,80})$").is_match(&id).then_some(id)
}

/// The Chrome plugin: what to visit, and what it saw.
fn plugin_api(cx: &Cx, path: &str) -> R {
    if !allowed(cx, "EXTENSION_TOKEN") {
        return json_error(401, "bad token");
    }
    let db = &cx.db;
    if path == "/api/groups" {
        return Ok(json_out(&json!({"groups": db.all("SELECT id, name, url, last_scan_at FROM groups ORDER BY last_scan_at IS NOT NULL, last_scan_at", json!([]))?})));
    }
    if path == "/api/targets" {
        // Every group and every tracked page, the ones scanned longest ago first.
        let t = db.all("SELECT url FROM (
            SELECT 'https://www.facebook.com/groups/' || id || '/?sorting_setting=CHRONOLOGICAL' url, last_scan_at FROM groups
            UNION ALL SELECT url, last_scan_at FROM tracked_pages) ORDER BY last_scan_at IS NOT NULL, last_scan_at", json!([]))?;
        return Ok(json_out(&json!({"targets": t.iter().map(|r| &r["url"]).collect::<Vec<_>>()})));
    }
    if path != "/api/capture" || !cx.req.is_post() {
        return json_error(404, "not found");
    }
    let sent = Value::Object(cx.req.json());
    db.locked(|| capture(cx, &sent))
}

fn capture(cx: &Cx, sent: &Value) -> R {
    let db = &cx.db;
    let group_id = |v: &Value| s(v).chars().filter(|c| c.is_ascii_alphanumeric() || "_.-".contains(*c)).collect::<String>();
    let name = |v: &Value| php::cut(s(v).trim(), 200);
    let group = |id: &str, name: &str| db.run("INSERT INTO groups(id, name, url, created_at) VALUES(?,?,?,?)
        ON CONFLICT(id) DO UPDATE SET name = COALESCE(NULLIF(excluded.name, ''), groups.name)", json!([id, name, format!("https://www.facebook.com/groups/{id}/"), now()]));
    let (mut groups, mut pages, mut posts) = (0, 0, 0);
    for g in list(&sent["groups"]).iter().take(500) {
        let id = group_id(&g["id"]);
        if id.is_empty() {
            continue;
        }
        group(&id, &name(&g["name"]))?;
        let (members, privacy) = (i(&g["members"]), if g["privacy"] == "public" || g["privacy"] == "private" { &g["privacy"] } else { &Value::Null });
        if (1..500_000_000).contains(&members) {
            db.run("UPDATE groups SET members = ? WHERE id = ?", json!([members, id]))?;
            db.run("INSERT INTO group_stats(group_id, day, members) VALUES(?, ?, ?) ON CONFLICT(group_id, day) DO UPDATE SET members = excluded.members", json!([id, today(), members]))?;
        }
        db.run("UPDATE groups SET privacy = COALESCE(?, privacy) WHERE id = ?", json!([privacy, id]))?;
        groups += 1;
    }
    for p in list(&sent["posts"]).iter().take(200) {
        let (gid, text) = (group_id(&p["group_id"]), s(&p["text"]).trim().to_string());
        if gid.is_empty() || text.chars().count() < 3 {
            continue;
        }
        let gname = name(&p["group_name"]);
        group(&gid, &gname)?;
        let url = Some(s(&p["url"])).filter(|u| re!(r"^https://(www|m|web)\.facebook\.com/").is_match(u)).unwrap_or_default();
        let ext = match s(&p["ext_id"]) {
            e if e.is_empty() || e == "0" => format!("h{}", &Sha1::digest(format!("{gid}|{}", php::cut(&text, 300))).iter().map(|b| format!("{b:02x}")).collect::<String>()[..20]),
            e => php::cut(&e, 80),
        };
        let from = if gname.is_empty() { &gid } else { &gname };
        posts += fb::save_post(cx, "group", &gid, from, &ext, &php::cut(s(&p["author"]).trim(), 120), &text, &url, Value::Null)?;
    }
    // From the lists "Your pages" and "Liked": own wins over liked.
    for p in list(&sent["pages"]).iter().take(1000) {
        let Some(id) = page_id(&p["id"]) else { continue };
        let url = id.strip_prefix("id:").map_or_else(|| format!("https://www.facebook.com/{id}"), |n| format!("https://www.facebook.com/profile.php?id={n}"));
        db.run("INSERT INTO tracked_pages(id, name, url, kind, created_at) VALUES(?,?,?,?,?)
            ON CONFLICT(id) DO UPDATE SET name = COALESCE(NULLIF(excluded.name, ''), tracked_pages.name),
            kind = CASE WHEN excluded.kind = 'own' THEN 'own' ELSE tracked_pages.kind END", json!([id, name(&p["name"]), url, if p["kind"] == "own" { "own" } else { "liked" }, now()]))?;
        pages += 1;
    }
    // A visit to a page we track: one snapshot a day.
    let visit = &sent["page_visit"];
    if let Some(id) = page_id(&visit["id"]) {
        let count = |k: &str| Some(i(&visit[k])).filter(|n| (1..5_000_000_000).contains(n));
        let (f, l) = (count("followers"), count("likes"));
        let known = db.run("UPDATE tracked_pages SET followers = COALESCE(?, followers), likes = COALESCE(?, likes), name = COALESCE(NULLIF(?, ''), name), last_scan_at = ? WHERE id = ?",
            json!([f, l, name(&visit["name"]), now(), id]))?;
        if known > 0 && (f.is_some() || l.is_some()) {
            db.run("INSERT INTO page_stats(page_id, day, followers, likes) VALUES(?,?,?,?) ON CONFLICT(page_id, day)
                DO UPDATE SET followers = COALESCE(excluded.followers, page_stats.followers), likes = COALESCE(excluded.likes, page_stats.likes)", json!([id, today(), f, l]))?;
        }
    }
    if yes(&sent["scanned_group"]) {
        db.run("UPDATE groups SET last_scan_at = ? WHERE id = ?", json!([now(), s(&sent["scanned_group"])]))?;
    }
    cx.set("ext_last_seen", now().into())?;
    Ok(json_out(&json!({"ok": true, "groups": groups, "pages": pages, "new_posts": posts})))
}

pub fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())))
}
/// A zip file, not compressed.
fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut dir) = (vec![], vec![]);
    let put = |to: &mut Vec<u8>, short: &[u16]| short.iter().for_each(|n| to.extend(n.to_le_bytes()));
    for (name, body) in files {
        let at = out.len() as u32;
        let mut about = vec![];
        put(&mut about, &[20, 0x800, 0, 0, 0x5b21]); // version, UTF-8 names, stored, time, 1 January 2025's day
        for n in [crc32(body), body.len() as u32, body.len() as u32] {
            about.extend(n.to_le_bytes());
        }
        put(&mut about, &[name.len() as u16, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&about);
        out.extend(name.as_bytes());
        out.extend(body);
        dir.extend(b"PK\x01\x02\x14\x00");
        dir.extend(&about);
        put(&mut dir, &[0, 0, 0, 0, 0]);
        dir.extend(at.to_le_bytes());
        dir.extend(name.as_bytes());
    }
    let (n, size, at) = (files.len() as u16, dir.len() as u32, out.len() as u32);
    out.extend(dir);
    out.extend(b"PK\x05\x06");
    put(&mut out, &[0, 0, n, n]);
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    put(&mut out, &[0]);
    out
}

/// The plugin with this server's address and key inside.
fn plugin_zip(cx: &Cx) -> R {
    let mut files = vec![];
    for f in std::fs::read_dir(format!("{ROOT}/extension"))? {
        let f = f?;
        let name = f.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') && name != "config.js" && f.path().is_file() {
            files.push((format!("group-stats-plugin/{name}"), std::fs::read(f.path())?));
        }
    }
    let about = json!({"server": "https://groupstats.fullstackpartner.com", "token": cx.env("EXTENSION_TOKEN")});
    files.push(("group-stats-plugin/config.js".into(), format!("self.FBG_CONFIG = {about};\n").into_bytes()));
    files.sort();
    Ok(Resp::new("application/zip", zip(&files)).header("content-disposition", "attachment; filename=\"group-stats-plugin.zip\""))
}

fn cron() -> R<()> {
    let core = Core::open()?;
    let lock = std::fs::File::create(format!("{}/cron.lock", core.folder))?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let note = |kind: &str, r: R<()>| r.or_else(|e| core.log(kind, &why(e)));
    let minute = php::int(&date("i", php::time()));
    // Nothing to ask while the token is dead: 28 pages answered with an error every 5 minutes for weeks.
    let mut live = false;
    note("cron", (|| {
        live = !core.setting("fb_user_token")?.is_empty() && fb::ready(&core)? && yes(&fb::status(&core)?["connected"]);
        Ok(())
    })())?;
    if live {
        note("mod", ai::moderate(&core).map(|_| ()))?;
    }
    note("video", videos::scan(&core).and_then(|()| videos::tick(&core)))?;
    if minute % 15 >= 5 {
        return Ok(());
    }
    if live {
        note("cron", (|| {
            if minute < 5 {
                fb::sync_pages(&core)?; // the list rarely changes: once an hour
            }
            fb::sync_page_posts(&core).map(|_| ())
        })())?;
    }
    ai::review_pending(&core, 60)?;
    core.db.run("DELETE FROM posts WHERE seen = 1 AND captured_at < datetime('now', '-90 days')", json!([]))?;
    Ok(())
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("cron") {
        if let Err(e) = cron() {
            eprintln!("{}", why(e));
            std::process::exit(1);
        }
        return;
    }
    web::keep_sessions(30);
    let sessions = std::env::var("SESSIONS").unwrap_or_else(|_| format!("{}/sessions", data("/var/lib/fbgroups")));
    serve(Site { listen: "127.0.0.1:3279", session: Some(("fbg", sessions.into())), max_body: 4 << 20 }, (), handle);
}

#[cfg(test)]
#[test]
fn small_things() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(build(&[("a b", "x~y/é")]), "a+b=x%7Ey%2F%C3%A9");
    let to = |t: &str| go(t).unwrap().headers.last().unwrap().1.clone();
    assert!(to("//evil.example") == "/" && to("https://evil.example") == "/" && to("/a?b=1") == "/a?b=1" && to("/\\evil.example") == "/");
    assert!(page_id(&json!("ID:12")).as_deref() == Some("id:12") && page_id(&json!("a/b")).is_none());
}
