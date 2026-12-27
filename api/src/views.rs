//! The owner's pages. Every value from outside goes through `h`.
use crate::{Core, Cx, ago, ai, enc, fb, h, list, raw, why};
use smallweb::*;

pub fn stat(n: i64, label: &str) -> String {
    format!(r#"<div class="stat"><b>{n}</b><span>{label}</span></div>"#)
}
fn on(yes: bool, text: &'static str) -> &'static str {
    if yes { text } else { "" }
}
/// A field of a row, safe to print.
fn t(row: &Value, k: &str) -> String {
    h(&s(&row[k]))
}
fn lines(text: &str) -> String {
    h(text).replace('\n', "<br />\n")
}

pub fn layout(cx: &mut Cx, title: &str, active: &str, body: &str) -> R {
    let new = i(&cx.db.val("SELECT COUNT(*) FROM posts WHERE seen = 0", json!([]))?);
    let mut nav = String::new();
    for (href, label) in [("/", "What&#039;s new"), ("/all", "All posts"), ("/groups", "Groups"), ("/stats", "Stats"), ("/pages", "Pages"), ("/moderation", "Moderation"), ("/videos", "Videos"), ("/logs", "Logs"), ("/settings", "Settings")] {
        let badge = if href == "/" && new > 0 { format!(r#" <span class="badge">{new}</span>"#) } else { String::new() };
        nav += &format!(r#"<a href="{href}"{}>{label}{badge}</a>"#, on(active == href, r#" class="on""#));
    }
    let hidden = cx.hidden();
    let flash = flash(&cx.take_flash());
    Ok(html(format!(r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{title} | Group Dashboard</title><link rel="icon" href="/assets/icon.svg"><link rel="stylesheet" href="/assets/app.css?v=3"></head><body><header class="top"><div class="wrap"><a class="brand" href="/"><img src="/assets/icon.svg" alt=""> Group Dashboard</a> <nav>{nav}</nav> <form method="post" action="/sync" class="sync">{hidden}<button>Sync + AI review</button></form></div></header><main class="wrap">{flash}{body}</main><script src="/assets/app.js?v=1"></script></body></html>"#)))
}
pub fn flash(msg: &str) -> String {
    if msg.is_empty() { String::new() } else { format!(r#"<div class="flash">{}</div>"#, h(msg)) }
}

/// No password form on purpose: Google took the old one for a fake Facebook login (2026-12-09).
/// The owner uses one address: /login?login=EMAIL&password=PASSWORD
pub fn login(cx: &mut Cx) -> Resp {
    let flash = flash(&cx.take_flash());
    html(format!(r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Private | Group Dashboard</title><link rel="icon" href="/assets/icon.svg"><link rel="stylesheet" href="/assets/app.css?v=3"></head><body class="login"><div class="card loginbox"><h1><img src="/assets/icon.svg" alt=""> Group Dashboard</h1>{flash}<p>A private analytics tool used only by its owner. There is no sign-up and nothing to log in to here.</p><p class="muted">Not affiliated with, endorsed by or connected to Meta or Facebook. Never enter your Facebook password on any site other than facebook.com.</p></div></body></html>"#))
}

pub fn privacy(c: &Core) -> Resp {
    html(format!(r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Privacy | Group Stats</title><link rel="stylesheet" href="/assets/app.css?v=3"><main class="wrap"><div class="card"><h1>Privacy policy</h1><p>Group Stats (groupstats.fullstackpartner.com, the Group Dashboard and the Group Stats Chrome plugin) is used by one person, the site owner, to follow their own Facebook groups and pages.</p><h2>What the plugin reads</h2><p>Only while you are logged in to Facebook in Chrome, and only on facebook.com: the names and addresses of the groups you are a member of and the pages you run or like, the member count of each group, the follower and like counts of each page, and the text and author name of group posts shown on screen. It never posts, likes, comments or sends messages, and it does not read private messages, passwords or anything outside facebook.com.</p><h2>Where it goes</h2><p>The plugin sends this only to groupstats.fullstackpartner.com, a server in Germany, using a key that belongs to the owner's account. It is stored there to draw the statistics and, if the owner turns it on, to have posts summarised by an AI model (Anthropic Claude). Nothing is sold, shared or used for advertising.</p><h2>Facebook Stories screensaver</h2><p>When you log in with Facebook from the Facebook Stories screensaver, this server asks Facebook for read-only access to the Pages you manage and passes the access tokens straight to the screensaver on your computer. The tokens are deleted here as soon as the screensaver has them, and after 15 minutes at the latest. We keep the e-mail address you typed, your Facebook name and how many Pages you have, to know who uses the screensaver and to contact you about it. We never post anything or read your friends or messages.</p><p>The screensaver also sends its log here, so problems can be found and fixed: starts, errors, how many posts were fetched, the names and numbers of your Pages, the version of the screensaver and of Windows, and a random number for your computer. Your Facebook login and your posts are not in it. It is deleted after 30 days. Turn it off in the screensaver's settings: untick Send the log.</p><h2>Removing data</h2><p>Remove the plugin in chrome://extensions to stop all collection. To have stored data deleted, email {}.</p></div></main>"#, h(&c.env("ADMIN_EMAIL"))))
}

pub fn strip(c: &Core) -> R<String> {
    let last = c.setting("ext_last_seen")?;
    let fb = if c.setting("fb_user_token")?.is_empty() { r#"<a class="warn" href="/settings#facebook">Facebook not connected</a>"#.into() } else { format!(r#"<span class="ok">Facebook: {}</span>"#, h(&c.setting("fb_user_name")?)) };
    let ai = if ai::ready(c)? { r#"<span class="ok">AI review on</span>"# } else { r#"<a class="warn" href="/settings#ai">AI key missing</a>"# };
    let ext = if last.is_empty() { r#"<a class="warn" href="/settings#extension">Extension not installed</a>"#.into() } else { format!(r#"<span class="ok">Extension: last capture {}</span>"#, ago(&last)) };
    Ok(format!(r#"<div class="strip">{fb} {ai} {ext}</div>"#))
}

pub fn posts(cx: &mut Cx, new: bool) -> R {
    let (src, f, q) = (cx.req.query("src").to_string(), cx.req.query("f").to_string(), cx.req.query("q").trim().to_string());
    let (mut conds, mut args) = (vec![], vec![]);
    if new {
        conds.push("seen = 0");
    }
    if !src.is_empty() {
        conds.push(if src == "group" || src == "page" { "source = ?" } else { "source_id = ?" });
        args.push(json!(src));
    }
    conds.extend(match f.as_str() {
        "hot" => Some("ai_priority >= 4"),
        "leads" => Some("ai_category IN ('lead', 'opportunity')"),
        "bad" => Some("(ai_category IN ('spam', 'rule_violation') OR (ai_flags IS NOT NULL AND ai_flags != ''))"),
        "questions" => Some("ai_category = 'question'"),
        "unreviewed" => Some("ai_status != 'done'"),
        _ => None,
    });
    if !q.is_empty() {
        conds.push("(text LIKE ? OR author LIKE ? OR source_name LIKE ?)");
        args.extend([json!(format!("%{q}%")), json!(format!("%{q}%")), json!(format!("%{q}%"))]);
    }
    let cond = if conds.is_empty() { String::new() } else { format!("WHERE {}", conds.join(" AND ")) };
    let page = php::int(cx.req.query("p")).clamp(1, 1_000_000);
    const PER: i64 = 50;
    let args = Value::Array(args);
    let total = i(&cx.db.val(&format!("SELECT COUNT(*) FROM posts {cond}"), args.clone())?);
    let order = if new { "COALESCE(ai_priority, 0) DESC, captured_at DESC" } else { "captured_at DESC, id DESC" };
    let posts = cx.db.all(&format!("SELECT * FROM posts {cond} ORDER BY {order} LIMIT {PER} OFFSET {}", (page - 1) * PER), args)?;

    let hidden = cx.hidden();
    let mut out = strip(cx)?;
    if new {
        let n = cx.db.one("SELECT COUNT(*) n, SUM(ai_priority >= 4) hot, SUM(ai_category IN ('lead','opportunity')) leads,
            SUM(ai_category IN ('spam','rule_violation')) bad, COUNT(DISTINCT source_id) sources FROM posts WHERE seen = 0", json!([]))?.unwrap_or_default();
        out += &format!(r#"<section class="stats">{}{}{}{}{}</section>"#, stat(i(&n["n"]), "new posts"), stat(i(&n["hot"]), "need attention (4+)"), stat(i(&n["leads"]), "leads + opportunities"), stat(i(&n["bad"]), "spam / rule breaks"), stat(i(&n["sources"]), "groups + pages with news"));
        // What is new in each group and page.
        let by = cx.db.all("SELECT source, source_id, source_name, COUNT(*) n, MAX(ai_priority) top FROM posts WHERE seen = 0 GROUP BY source, source_id ORDER BY top DESC, n DESC LIMIT 40", json!([]))?;
        if !by.is_empty() {
            out += r#"<section class="sources">"#;
            for b in &by {
                let top = if yes(&b["top"]) { format!(r#" <span class="pri p{0}">{0}</span>"#, i(&b["top"])) } else { String::new() };
                out += &format!(r#"<a class="src{}" href="/?src={}"><span class="kind {3}">{3}</span> {2} <b>{4}</b>{top}</a>"#, on(b["source_id"] == src.as_str(), " on"), enc(&s(&b["source_id"])), t(b, "source_name"), t(b, "source"), i(&b["n"]));
            }
            out += "</section>";
        }
    }

    let base = if new { "/" } else { "/all" };
    let link = |f: &str, src: &str| {
        let all = [("f", f), ("src", src), ("q", q.as_str())];
        let some: Vec<_> = all.into_iter().filter(|(_, v)| !v.is_empty() && *v != "0").collect();
        h(&crate::build(&some))
    };
    let mut chips = String::new();
    for (k, label) in [("", "All"), ("hot", "Priority 4+"), ("leads", "Leads"), ("questions", "Questions"), ("bad", "Spam / flags"), ("unreviewed", "Not reviewed")] {
        chips += &format!(r#"<a class="chip{}" href="{base}?{}">{label}</a>"#, on(f == k, " on"), link(k, &src));
    }
    for (k, label) in [("group", "Groups only"), ("page", "Pages only")] {
        chips += &format!(r#"<a class="chip{}" href="{base}?{}">{label}</a>"#, on(src == k, " on"), link(&f, if src == k { "" } else { k }));
    }
    out += &format!(r#"<div class="toolbar"><div class="chips">{chips}</div><form class="search" method="get" action="{base}"><input type="hidden" name="f" value="{}"><input type="hidden" name="src" value="{}"><input name="q" value="{}" placeholder="Search posts"></form>"#, h(&f), h(&src), h(&q));
    if new && total > 0 {
        out += &format!(r#"<form method="post" action="/posts/seen">{hidden}<button>Mark all as seen</button></form>"#);
    }
    out += "</div>";
    if posts.is_empty() {
        out += if new { r#"<div class="empty">Nothing new. Open your groups with the extension installed, or press <b>Sync + AI review</b>.</div>"# } else { r#"<div class="empty">No posts yet.</div>"# };
    }
    let ai = ai::ready(cx)?;
    for p in &posts {
        out += &card(p, ai, &hidden);
    }
    if total > PER {
        let to = |p: i64| {
            let mut all = cx.req.query.clone();
            all.insert("p".into(), p.to_string().into());
            let all: Vec<_> = all.iter().filter_map(|(k, v)| Some((k.as_str(), v.as_str()?))).collect();
            h(&crate::build(&all))
        };
        let newer = if page > 1 { format!(r#"<a href="?{}">Newer</a>"#, to(page - 1)) } else { String::new() };
        let older = if page * PER < total { format!(r#"<a href="?{}">Older</a>"#, to(page + 1)) } else { String::new() };
        out += &format!(r#"<div class="pager">{newer}<span>Page {page} of {}</span>{older}</div>"#, (total + PER - 1) / PER);
    }
    layout(cx, if new { "What's new" } else { "All posts" }, base, &out)
}

fn card(p: &Value, ai: bool, hidden: &str) -> String {
    let some = |k: &str| yes(&p[k]);
    let when = if some("posted_at") { ago(&s(&p["posted_at"])) } else { format!("seen {}", ago(&s(&p["captured_at"]))) };
    let review = match p["ai_status"].as_str() {
        Some("done") => {
            let flags = if some("ai_flags") { format!(r#"<span class="flags">{}</span>"#, t(p, "ai_flags")) } else { String::new() };
            let act = if some("ai_action") { format!(r#"<p class="act"><b>Do:</b> {}</p>"#, t(p, "ai_action")) } else { String::new() };
            let reply = if some("ai_reply") { format!(r#"<div class="reply"><p>{}</p><button type="button" class="copy" data-copy="{}">Copy reply</button></div>"#, lines(&s(&p["ai_reply"])), t(p, "ai_reply")) } else { String::new() };
            format!(r#"<div class="ai"><div class="ai-head"><span class="pri p{0}">{0}</span><span class="cat c-{1}">{2}</span>{flags}</div><p class="sum">{3}</p>{act}{reply}</div>"#, i(&p["ai_priority"]), t(p, "ai_category"), t(p, "ai_category").replace('_', " "), t(p, "ai_summary"))
        }
        Some("error") => format!(r#"<div class="ai err">AI review failed: {}</div>"#, t(p, "ai_error")),
        _ => format!(r#"<div class="ai pending">{}</div>"#, if ai { "Waiting for AI review" } else { "AI review off: add a Claude API key in Settings" }),
    };
    let open = if some("url") {
        format!(r#"<a class="btn" href="{}" target="_blank" rel="noopener">Open on Facebook</a>"#, t(p, "url"))
    } else if p["source"] == "group" {
        format!(r#"<a class="btn" href="https://www.facebook.com/groups/{}/" target="_blank" rel="noopener">Open group</a>"#, raw(&s(&p["source_id"])))
    } else {
        String::new()
    };
    let id = i(&p["id"]);
    let seen = if some("seen") { String::new() } else { format!(r#"<form method="post" action="/posts/seen">{hidden}<input type="hidden" name="id" value="{id}"><button>Seen</button></form>"#) };
    let again = if ai { format!(r#"<form method="post" action="/posts/review">{hidden}<input type="hidden" name="id" value="{id}"><button>{}</button></form>"#, if p["ai_status"] == "done" { "Review again" } else { "Review now" }) } else { String::new() };
    let author = if some("author") { t(p, "author") } else { "Unknown".into() };
    format!(r#"<article class="post{}"><div class="meta"><span class="kind {1}">{1}</span> <a href="/all?src={2}">{3}</a> <span class="dot">·</span> {author} <span class="dot">·</span> <span class="muted">{when}</span></div><div class="text clamp">{4}</div>{review}<div class="actions">{open}{seen}{again}</div></article>"#,
        on(some("seen"), " seen"), t(p, "source"), enc(&s(&p["source_id"])), t(p, "source_name"), lines(&s(&p["text"])))
}

pub fn pages(cx: &mut Cx) -> R {
    let mut out = strip(cx)?;
    if cx.setting("fb_user_token")?.is_empty() {
        let (to, label) = if fb::ready(cx)? { ("/fb/connect", "Connect Facebook") } else { ("/settings#facebook", "Set up Facebook first") };
        out += &format!(r#"<div class="card"><h2>Connect Facebook to see your pages</h2><p>Log in once with Facebook and every page you manage shows up here, with a button to post on it.</p><a class="btn primary" href="{to}">{label}</a></div>"#);
        return layout(cx, "Pages", "/pages", &out);
    }
    let all = cx.db.all("SELECT p.*, (SELECT COUNT(*) FROM posts WHERE source = 'page' AND source_id = p.id AND seen = 0) new_posts FROM pages p ORDER BY can_post DESC, name", json!([]))?;
    let can: Vec<&Value> = all.iter().filter(|p| yes(&p["can_post"])).collect();
    if !can.is_empty() {
        let opts: String = can.iter().map(|p| format!(r#"<option value="{}"{}>{}</option>"#, t(p, "id"), on(p["id"] == cx.req.query("to"), " selected"), t(p, "name"))).collect();
        out += &format!(r#"<form class="card compose" method="post" action="/pages/post" id="compose">{}<h2>Post on a page</h2><label>Page<select name="page_id">{opts}</select></label><label>Message<textarea name="message" rows="4" required></textarea></label><label>Link (optional)<input name="link" type="url" placeholder="https://"></label><button class="primary" data-confirm="Publish this post now?">Publish</button></form>"#, cx.hidden());
    }
    out += &format!(r#"<h2 class="h">Your pages <span class="muted">{} total, {} you can post on</span> <a class="btn small" href="/fb/connect">Refresh from Facebook</a></h2><div class="grid">"#, all.len(), can.len());
    for p in &all {
        let id = enc(&s(&p["id"]));
        let picture = if yes(&p["picture"]) { format!(r#"<img src="{}" alt="" loading="lazy">"#, t(p, "picture")) } else { r#"<div class="ph"></div>"#.into() };
        let fans = if p["fan_count"].is_null() { String::new() } else { format!(" · {} followers", php::number_format(i(&p["fan_count"]) as f64, 0)) };
        let new = if yes(&p["new_posts"]) { format!(r#" <a class="tag new" href="/?src={id}">{} new</a>"#, i(&p["new_posts"])) } else { String::new() };
        let (tag, post) = if yes(&p["can_post"]) { (r#"<span class="tag ok">Can post</span>"#, format!(r#"<a class="btn" href="/pages?to={id}#compose">Post</a>"#)) } else { (r#"<span class="tag">View only</span>"#, String::new()) };
        out += &format!(r#"<div class="card pagecard">{picture}<div><h3>{}</h3><p class="muted">{}{fans}</p><p>{tag}{new}</p><div class="actions"><a class="btn" href="{}" target="_blank" rel="noopener">Open</a>{post}<a class="btn" href="/all?src={id}">Posts</a></div></div></div>"#, t(p, "name"), t(p, "category"), t(p, "link"));
    }
    out += "</div>";
    layout(cx, "Pages", "/pages", &out)
}

pub fn moderation(cx: &mut Cx) -> R {
    let mode = ai::mode(cx)?;
    let f = if cx.req.query.contains_key("f") { cx.req.query("f").to_string() } else { "hidden".into() };
    let filter = match f.as_str() {
        "flagged" => "verdict = 'insult' AND hidden = 0",
        "all" => "1",
        "approved" => "verdict = 'approved'",
        _ => "hidden = 1",
    };
    let n = cx.db.one("SELECT COUNT(*) n, SUM(hidden = 1) hidden, SUM(verdict = 'insult' AND hidden = 0) flagged,
        SUM(verdict = 'pending') pending, SUM(hidden = 1 AND hidden_at > datetime('now', '-1 day')) today FROM moderation", json!([]))?.unwrap_or_default();
    let items = cx.db.all(&format!("SELECT * FROM moderation WHERE {filter} ORDER BY COALESCE(hidden_at, captured_at) DESC, id DESC LIMIT 100"), json!([]))?;
    let hidden = cx.hidden();

    let mut out = strip(cx)?;
    if !cx.setting("fb_user_token")?.is_empty() && cx.db.one("SELECT 1 FROM pages WHERE tasks LIKE '%MODERATE%'", json!([]))?.is_none() {
        out += r#"<div class="card note"><p>To hide comments the app needs the <b>pages_manage_engagement</b> permission and the MODERATE task on your pages. Press <a href="/fb/connect">Reconnect Facebook</a> once and accept.</p></div>"#;
    }
    out += &format!(r#"<section class="stats">{}{}{}{}{}</section>"#, stat(i(&n["hidden"]), "hidden in total"), stat(i(&n["today"]), "hidden last 24 h"), stat(i(&n["flagged"]), "flagged, still visible"), stat(i(&n["n"]), "comments checked"), stat(i(&n["pending"]), "waiting for AI"));
    let modes: String = [("auto", "Hide automatically"), ("review", "Only flag, I decide"), ("off", "Off")].iter().map(|(k, l)| format!(r#"<option value="{k}"{}>{l}</option>"#, on(mode == *k, " selected"))).collect();
    out += &format!(r#"<details class="card"{}><summary><b>How moderation works</b> (mode: {})</summary><p>Every 5 minutes the latest comments and visitor posts on all your pages are read and Claude checks them against your rules. Insulting ones are hidden on Facebook: the writer and their friends still see it, everyone else does not, so it rarely starts a fight. Press <b>Unhide</b> to undo; the AI will then leave that comment alone.</p><form method="post" action="/moderation/settings" class="form">{hidden}<label>Mode<select name="mod_mode">{modes}</select></label><label>What counts as insulting? (your rules, any language)<textarea name="mod_rules" rows="5">{}</textarea></label><button class="primary">Save</button></form></details>"#, on(!yes(&n["n"]), " open"), h(&mode), h(&ai::rules(cx)?));
    let chips: String = [("hidden", "Hidden"), ("flagged", "Flagged, visible"), ("approved", "Unhidden by you"), ("all", "Everything checked")].iter().map(|(k, l)| format!(r#"<a class="chip{}" href="/moderation?f={k}">{l}</a>"#, on(f == *k, " on"))).collect();
    out += &format!(r#"<div class="toolbar"><div class="chips">{chips}</div><form method="post" action="/moderation/run">{hidden}<button>Check now</button></form></div>"#);
    if items.is_empty() {
        out += r#"<div class="empty">Nothing here yet.</div>"#;
    }
    for it in &items {
        let is_hidden = yes(&it["hidden"]);
        let tag = match (is_hidden, it["verdict"].as_str()) {
            (true, _) => format!(r#"<span class="tag warn">Hidden{}</span>"#, if yes(&it["hidden_by"]) { format!(" by {}", if it["hidden_by"] == "ai" { "AI".into() } else { t(it, "hidden_by") }) } else { String::new() }),
            (_, Some("insult")) => r#"<span class="tag warn">Flagged</span>"#.into(),
            (_, Some("approved")) => r#"<span class="tag ok">Approved by you</span>"#.into(),
            (_, Some("pending")) => r#"<span class="tag">Waiting</span>"#.into(),
            _ => r#"<span class="tag ok">OK</span>"#.into(),
        };
        let (to, label) = if is_hidden { ("unhide", "Unhide") } else { ("hide", "Hide") };
        let sev = i(&it["severity"]);
        let reason = if yes(&it["reason"]) { format!(r#"<div class="ai"><div class="ai-head">{}<span class="sum">{}</span></div></div>"#, if sev > 0 { format!(r#"<span class="pri p{}">{sev}</span>"#, (sev + 2).min(5)) } else { String::new() }, t(it, "reason")) } else { String::new() };
        let error = if yes(&it["error"]) { format!(r#"<div class="ai err">Facebook: {}</div>"#, t(it, "error")) } else { String::new() };
        let open = if yes(&it["url"]) { format!(r#"<a class="btn" href="{}" target="_blank" rel="noopener">Open on Facebook</a>"#, t(it, "url")) } else { String::new() };
        let author = if yes(&it["author"]) { t(it, "author") } else { "Unknown".into() };
        let when = ago(&s(if yes(&it["created_at"]) { &it["created_at"] } else { &it["captured_at"] }));
        out += &format!(r#"<article class="post"><div class="meta"><span class="kind page">{}</span> {} <span class="dot">·</span> {author} <span class="dot">·</span> <span class="muted">{when}</span> {tag}</div><div class="text clamp">{}</div>{reason}{error}<div class="actions">{open}<form method="post" action="/moderation/{to}">{hidden}<input type="hidden" name="id" value="{}"><button>{label}</button></form></div></article>"#, t(it, "kind"), t(it, "page_name"), lines(&s(&it["text"])), i(&it["id"]));
    }
    layout(cx, "Moderation", "/moderation", &out)
}

pub fn groups(cx: &mut Cx) -> R {
    let all = cx.db.all("SELECT g.*, COUNT(p.id) total, SUM(p.seen = 0) new_posts, MAX(p.captured_at) last_post, MAX(p.ai_priority * (p.seen = 0)) top
        FROM groups g LEFT JOIN posts p ON p.source = 'group' AND p.source_id = g.id GROUP BY g.id ORDER BY new_posts DESC, g.name", json!([]))?;
    let mut out = strip(cx)? + r#"<div class="card note"><p>Facebook closed its Groups API in 2024, so groups are read by the <a href="/settings#extension">browser extension</a> while you are logged in to Facebook. Use the extension button <b>Scan all my groups</b> to visit every group once, or just browse Facebook as normal and new posts are picked up.</p></div>"#;
    if all.is_empty() {
        out += r#"<div class="empty">No groups yet. Install the extension, then open <a href="https://www.facebook.com/groups/joins/" target="_blank" rel="noopener">facebook.com/groups/joins</a> to import your groups.</div>"#;
        return layout(cx, "Groups", "/groups", &out);
    }
    out += &format!(r#"<h2 class="h">Your groups <span class="muted">{}</span></h2><div class="table"><table><thead><tr><th>Group</th><th>New</th><th>Top priority</th><th>Posts</th><th>Last scanned</th><th></th></tr></thead><tbody>"#, all.len());
    for g in &all {
        let id = enc(&s(&g["id"]));
        let new = if yes(&g["new_posts"]) { format!(r#"<a class="tag new" href="/?src={id}">{} new</a>"#, i(&g["new_posts"])) } else { r#"<span class="muted">0</span>"#.into() };
        let top = if yes(&g["top"]) { format!(r#"<span class="pri p{0}">{0}</span>"#, i(&g["top"])) } else { String::new() };
        let last = [&g["last_scan_at"], &g["last_post"]].into_iter().find(|v| yes(v)).map_or("never".into(), |v| ago(&s(v)));
        out += &format!(r#"<tr><td><a href="/all?src={id}">{}</a></td><td>{new}</td><td>{top}</td><td>{}</td><td class="muted">{last}</td><td><a class="btn small" href="{}" target="_blank" rel="noopener">Open</a></td></tr>"#, t(g, if yes(&g["name"]) { "name" } else { "id" }), i(&g["total"]), t(g, "url"));
    }
    out += "</tbody></table></div>";
    layout(cx, "Groups", "/groups", &out)
}

/// Which keys the app has and which it still needs; Facebook is asked whether its tokens still work.
fn tokens(c: &Core) -> R<String> {
    let row = |ok: bool, what: &str, info: &str, fix: &str| format!(r#"<tr><td>{}</td><td><b>{what}</b></td><td class="muted">{info}</td><td>{}</td></tr>"#, if ok { r#"<span class="tag ok">have</span>"# } else { r#"<span class="tag warn">missing</span>"# }, if ok { "" } else { fix });
    let paste = r##"<a class="btn small" href="#facebook">Paste token</a>"##;
    let add = r##"<a class="btn small" href="#facebook">Add</a>"##;
    let user = c.setting("fb_user_token")?;
    let (user_ok, user_info) = if user.is_empty() {
        (false, format!("Lists your pages. Needs: {}.", fb::needs().collect::<Vec<_>>().join(", ")))
    } else {
        match fb::call(c, "GET", "/debug_token", &[("input_token", &user), ("access_token", &user)]) {
            Ok(d) => {
                let d = &d["data"];
                let missing: Vec<&str> = fb::needs().filter(|n| !list(&d["scopes"]).iter().any(|s| s == n)).collect();
                let (valid, end) = (yes(&d["is_valid"]), i(&d["expires_at"]));
                (valid && missing.is_empty(), format!("{}, expires {}{}{}", h(&c.setting("fb_user_name")?), if end == 0 { "never".into() } else { date("Y-m-d H:i", end) + " UTC" },
                    if missing.is_empty() { ". All permissions present.".into() } else { format!(". <b>Missing permissions:</b> {}", missing.join(", ")) }, if valid { "" } else { " <b>Token no longer valid.</b>" }))
            }
            Err(e) => (false, format!("Saved but Facebook rejects it: {}", h(&why(e)))),
        }
    };
    let pages = c.db.all("SELECT name, can_post, token FROM pages WHERE token != '' ORDER BY name", json!([]))?;
    // They end together, so asking about one is enough.
    let pages_ok = pages.first().is_some_and(|p| fb::call(c, "GET", "/me", &[("fields", "id"), ("access_token", &s(&p["token"]))]).is_ok());
    let names: Vec<String> = pages.iter().map(|p| s(&p["name"]) + on(!yes(&p["can_post"]), " (read only)")).collect();
    let pages_info = if pages.is_empty() { "One per page, comes with the user token (or paste a page token).".into() } else { format!("{}{}: {}", on(!pages_ok, "<b>Expired, paste a new user token to renew.</b> "), pages.len(), h(&names.join(", "))) };
    let last = c.setting("ext_last_seen")?;
    let ext = if last.is_empty() { " Extension has never sent anything.".into() } else { format!(" Last capture {}.", ago(&last)) };
    Ok([r#"<div class="card" id="tokens"><h2>Tokens: have / missing</h2><div class="table"><table><thead><tr><th></th><th>Token</th><th>Status</th><th></th></tr></thead><tbody>"#.into(),
        row(user_ok, "Facebook user token", &user_info, paste),
        row(pages_ok, "Facebook page tokens", &pages_info, paste),
        row(!c.conf("FB_APP_ID")?.is_empty(), "Facebook App ID", "Needed for Connect Facebook and to make pasted tokens last 60 days instead of 1 hour.", add),
        row(!c.conf("FB_APP_SECRET")?.is_empty(), "Facebook App Secret", "Goes with the App ID.", add),
        row(ai::ready(c)?, "Claude API key", "AI review and auto-moderation.", r##"<a class="btn small" href="#ai">Add</a>"##),
        row(!c.env("EXTENSION_TOKEN").is_empty(), "Extension key", &format!("Lets the browser extension send groups.{ext}"), ""),
        "</tbody></table></div></div>".into()].concat())
}

pub fn settings(cx: &mut Cx) -> R {
    let hidden = cx.hidden();
    let (app, ready, has_ai) = (h(&cx.env("APP_URL")), fb::ready(cx)?, ai::ready(cx)?);
    let dis = |k: &str| on(!cx.env(k).is_empty(), " disabled");
    let mut out = tokens(cx)? + r#"<div class="card" id="facebook"><h2>1. Facebook (your pages)</h2>"#;
    if !cx.setting("fb_user_token")?.is_empty() {
        out += &format!(r#"<p><span class="tag ok">Connected</span> as <b>{}</b> since {}.</p><div class="actions"><a class="btn" href="/fb/connect">Reconnect</a><form method="post" action="/fb/disconnect">{hidden}<button data-confirm="Disconnect Facebook and forget all page tokens?">Disconnect</button></form></div>"#, h(&cx.setting("fb_user_name")?), ago(&cx.setting("fb_connected_at")?));
    } else if ready {
        out += r#"<p><a class="btn primary" href="/fb/connect">Connect Facebook</a></p>"#;
    }
    out += &format!(r#"<form method="post" action="/fb/token" class="form">{hidden}<label>Or paste an access token (user or page) <input name="token" type="password" autocomplete="off" required placeholder="EAA..."></label><p class="muted">Get one at <a href="https://developers.facebook.com/tools/explorer/" target="_blank" rel="noopener">Graph API Explorer</a>. We ask Facebook who it belongs to and show it here.</p><button class="primary">Check and save token</button></form>"#);
    out += &format!(r#"<details{}><summary>How to create the Facebook app (one time, 5 minutes)</summary><ol><li>Go to <a href="https://developers.facebook.com/apps/creation/" target="_blank" rel="noopener">developers.facebook.com/apps/creation</a> and create an app. Use case: <b>Other</b>, app type: <b>Business</b>.</li><li>Add the product <b>Facebook Login for Business</b> (or Facebook Login). Under its settings, add this Valid OAuth Redirect URI:<br><code>{}</code></li><li>App settings, Basic: set App Domain to <code>groupdash.fullstackpartner.com</code> and the privacy policy URL to <code>{app}/privacy</code>.</li><li>Copy the App ID and App Secret into the form below and press Save, then press Connect Facebook.</li><li>The app can stay in development mode: as the app admin you get all your pages without App Review.</li></ol></details>"#, on(!ready, " open"), h(&fb::redirect_uri(cx)));
    if !cx.env("FB_APP_ID").is_empty() {
        out += r#"<p class="muted">App ID is set in env.php.</p>"#;
    }
    let keep = "saved, leave blank to keep";
    out += &format!(r#"<form method="post" action="/settings" class="form">{hidden}<label>App ID<input name="FB_APP_ID" value="{}"{1}></label><label>App Secret<input name="FB_APP_SECRET" type="password" placeholder="{2}"{1}></label><button class="primary">Save</button></form></div>"#, h(&cx.setting("FB_APP_ID")?), dis("FB_APP_ID"), on(!cx.conf("FB_APP_SECRET")?.is_empty(), keep));

    let model = cx.conf_or("AI_MODEL", ai::MODEL)?;
    let models: String = [("claude-haiku-5-5", "Claude Haiku 5.5 (fast, cheapest)"), ("claude-sonnet-5-5", "Claude Sonnet 5.5 (smarter)"), ("claude-opus-5-5", "Claude Opus 5.5 (best, most expensive)")].iter().map(|(k, l)| format!(r#"<option value="{k}"{}>{l}</option>"#, on(model == *k, " selected"))).collect();
    out += &format!(r#"<div class="card" id="ai"><h2>2. AI review</h2><p>Every new post is read by Claude, which gives it a priority (1 to 5), a category, a one line summary, what you should do, and a suggested reply.</p><form method="post" action="/settings" class="form">{hidden}<label>Claude API key {}<input name="ANTHROPIC_API_KEY" type="password" placeholder="{}"{}></label><p class="muted">Get one at <a href="https://console.anthropic.com/settings/keys" target="_blank" rel="noopener">console.anthropic.com</a>. Haiku costs roughly 0.1 to 0.2 US cents per post.</p><label>Model<select name="AI_MODEL">{models}</select></label><label>What should the AI look for? (your instructions)<textarea name="ai_instructions" rows="5">{}</textarea></label><button class="primary">Save</button></form></div>"#,
        if has_ai { r#"<span class="tag ok">saved</span>"# } else { r#"<span class="tag warn">missing</span>"# }, if has_ai { keep } else { "sk-ant-..." }, dis("ANTHROPIC_API_KEY"), h(&ai::instructions(cx)?));

    out += &format!(r#"<div class="card" id="extension"><h2>3. Browser extension (your groups)</h2><p>Facebook has no API for groups anymore, so a small Chrome extension reads the posts in your groups while you are logged in, and sends them here. It only reads, it never posts or clicks Like.</p><ol><li><a class="btn primary" href="/extension.zip">Download extension</a> and unzip it (it already contains your server address and key).</li><li>In Chrome (or Edge/Brave) open <code>chrome://extensions</code>, turn on <b>Developer mode</b>, click <b>Load unpacked</b> and pick the unzipped folder.</li><li>Open <a href="https://www.facebook.com/groups/joins/" target="_blank" rel="noopener">facebook.com/groups/joins</a> once. Your groups are imported.</li><li>Click the extension icon and press <b>Scan all my groups</b>. A small window opens and visits each group, about one every 20 seconds, then closes again. Run it whenever you want an update.</li></ol><form method="post" action="/settings">{hidden}<label>Chrome Web Store link (once the plugin is approved)<input name="CHROME_STORE_URL" placeholder="https://chromewebstore.google.com/detail/..." value="{}"></label><button>Save</button></form><p class="muted">Key: <code>{}</code></p><p class="muted">Pace is kept slow on purpose: Facebook can lock accounts that load pages very fast.</p></div>"#, h(&cx.setting("CHROME_STORE_URL")?), h(&cx.env("EXTENSION_TOKEN")));

    let log: String = cx.db.all("SELECT * FROM log ORDER BY id DESC LIMIT 20", json!([]))?.iter().map(|l| format!(r#"<tr><td class="muted">{}</td><td>{}</td><td>{}</td></tr>"#, ago(&s(&l["at"])), t(l, "kind"), t(l, "msg"))).collect();
    out += &format!(r#"<div class="card"><h2>Log</h2>{}<p><a href="/logout">Log out</a></p></div>"#, if log.is_empty() { r#"<p class="muted">Empty.</p>"#.into() } else { format!(r#"<table class="log">{log}</table>"#) });
    layout(cx, "Settings", "/settings", &out)
}
