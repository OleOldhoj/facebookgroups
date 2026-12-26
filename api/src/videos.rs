//! Videos from a folder on the server go to a Facebook page, one every so many minutes.
use crate::views::{layout, stat, strip};
use crate::{Core, Cx, ago, fb, h, raw, service};
use smallweb::*;
use std::io::{Cursor, Read};
use std::path::Path;

fn folder(c: &Core) -> R<String> {
    let own = c.setting("vid_dir")?;
    Ok(if own.is_empty() { "/var/www/demos/media/fullstackpartner".into() } else { own.trim_end_matches('/').into() })
}
fn gap(c: &Core) -> R<i64> {
    let own = c.setting("vid_gap")?;
    Ok(if own.is_empty() { 60 } else { php::int(&own).max(5) })
}

/// Adds new files. Those with a title in video-meta.json are queued, the rest wait for the owner.
pub fn scan(c: &Core) -> R<()> {
    let meta: Value = std::fs::read_to_string(format!("{}/video-meta.json", c.folder)).ok().and_then(|t| t.parse().ok()).unwrap_or_default();
    let mut files: Vec<String> = std::fs::read_dir(folder(c)?).into_iter().flatten().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).filter(|f| !f.starts_with('.')).collect();
    files.sort();
    for kind in [".mp4", ".mov", ".webm", ".m4v"] {
        for file in &files {
            let Some(name) = file.strip_suffix(kind) else { continue };
            let m = &meta[file];
            let title = if m["title"].is_null() { name.replace(['-', '_'], " ").split(' ').map(view::ucfirst).collect::<Vec<_>>().join(" ") } else { s(&m["title"]) };
            let text = if m["description"].is_null() { "Made by fullstackpartner.com: https://fullstackpartner.com".into() } else { s(&m["description"]) };
            c.db.run("INSERT OR IGNORE INTO videos(file, title, description, status, created_at) VALUES(?,?,?,?,?)", json!([file, title, text, if yes(m) { "queued" } else { "new" }, now()]))?;
        }
    }
    Ok(())
}

/// Sends the next queued video when it is on and the time has come.
pub fn tick(c: &Core) -> R<()> {
    if c.setting("vid_running")? != "1" || c.setting("vid_page")?.is_empty() {
        return Ok(());
    }
    let wait = gap(c)? * 60 - 30;
    if php::ts(&c.setting("vid_last_at")?).is_some_and(|last| last > php::time() - wait) {
        return Ok(());
    }
    match c.db.one("SELECT * FROM videos WHERE status = 'queued' ORDER BY sort, id LIMIT 1", json!([]))? {
        Some(v) => upload(c, &v),
        None => {
            c.set("vid_running", "0".into())?;
            c.log("video", "Queue empty, uploading stopped.")
        }
    }
}

/// The form with the files, read from disk while it is sent.
fn send(url: &str, fields: &[(&str, &str)], files: &[(&str, &str, &Path)]) -> R<(u16, Value)> {
    let mark = php::token(16);
    let mut body: Box<dyn Read + Send + Sync> = Box::new(std::io::empty());
    let mut size = 0;
    let mut add = |part: Box<dyn Read + Send + Sync>, len: u64| {
        body = Box::new(std::mem::replace(&mut body, Box::new(std::io::empty())).chain(part));
        size += len;
    };
    let mut text = String::new();
    for (k, v) in fields {
        text += &format!("--{mark}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n");
    }
    for (k, kind, file) in files {
        let name = file.file_name().unwrap_or_default().to_string_lossy().replace(['"', '\r', '\n'], "_");
        text += &format!("--{mark}\r\nContent-Disposition: form-data; name=\"{k}\"; filename=\"{name}\"\r\nContent-Type: {kind}\r\n\r\n");
        add(Box::new(Cursor::new(text.clone())), text.len() as u64);
        let f = std::fs::File::open(file)?;
        let len = f.metadata()?.len();
        add(Box::new(f.take(len)), len);
        text = "\r\n".into();
    }
    text += &format!("--{mark}--\r\n");
    add(Box::new(Cursor::new(text.clone())), text.len() as u64);
    let r = ureq::post(url).timeout(std::time::Duration::from_secs(900)).set("Content-Type", &format!("multipart/form-data; boundary={mark}")).set("Content-Length", &size.to_string()).send(body);
    Ok(match r {
        Ok(r) | Err(ureq::Error::Status(_, r)) => (r.status(), r.into_string().unwrap_or_default().parse().unwrap_or_default()),
        Err(ureq::Error::Transport(e)) => (0, json!({"error": {"message": e.kind().to_string()}})),
    })
}

pub fn upload(c: &Core, v: &Value) -> R<()> {
    let page = c.setting("vid_page")?;
    let set = |status: &str, fb_id: Value, error: Value, at: Value| c.db.run("UPDATE videos SET status = ?, fb_id = ?, error = ?, uploaded_at = ?, page_id = ? WHERE id = ?", json!([status, fb_id, error, at, page, v["id"]]));
    let token = s(&c.db.val("SELECT token FROM pages WHERE id = ? AND can_post = 1", json!([page]))?);
    if token.is_empty() {
        set("failed", Value::Null, "You cannot post on the chosen page.".into(), now().into())?;
        return Ok(());
    }
    let file = s(&v["file"]);
    let path = format!("{}/{file}", folder(c)?);
    let path = Path::new(&path);
    if std::fs::File::open(path).is_err() {
        set("failed", Value::Null, format!("File missing: {}", path.display()).into(), now().into())?;
        return Ok(());
    }
    c.set("vid_last_at", now().into())?;
    set("uploading", Value::Null, Value::Null, Value::Null)?;
    let (thumb, title) = (path.with_extension("jpg"), php::cut(&s(&v["title"]), 255));
    let mut files = vec![("source", if file.ends_with(".webm") { "video/webm" } else { "video/mp4" }, path)];
    if thumb.is_file() {
        files.push(("thumb", "image/jpeg", &thumb));
    }
    let url = service(&format!("https://graph-video.facebook.com/{}/{page}/videos", fb::version(c)?));
    let (code, r) = send(&url, &[("access_token", &token), ("title", &title), ("description", &s(&v["description"])), ("published", "true")], &files)?;
    if yes(&r["id"]) {
        set("done", s(&r["id"]).into(), Value::Null, now().into())?;
        return c.log("video", &format!("Uploaded {file} as video {}", s(&r["id"])));
    }
    let e = if r["error"]["message"].is_null() { format!("HTTP {code}") } else { s(&r["error"]["message"]) };
    set("failed", Value::Null, php::cut(&e, 500).into(), now().into())?;
    c.log("video", &format!("{file}: {e}"))?;
    // A problem with the token or the rights fails every video: stop instead of burning through the queue.
    if [10, 100, 190, 200].contains(&i(&r["error"]["code"])) {
        c.set("vid_running", "0".into())?;
    }
    Ok(())
}

fn takes(c: &Core, n: i64) -> R<String> {
    let min = (n - 1).max(0) * gap(c)?;
    Ok(match min {
        ..120 => format!("{} min", min.max(5)),
        120..2880 => format!("{} hours", (min as f64 / 60.0).round()),
        _ => format!("{} days", (min as f64 / 1440.0).round()),
    })
}

pub fn view(cx: &mut Cx) -> R {
    scan(cx)?;
    let pages = cx.db.all("SELECT id, name FROM pages WHERE can_post = 1 ORDER BY name", json!([]))?;
    let f = if cx.req.query.contains_key("f") { cx.req.query("f").to_string() } else { "queued".into() };
    let filter = match f.as_str() {
        "new" | "done" | "failed" | "skipped" => format!("status = '{f}'"),
        "all" => "1".into(),
        _ => "status IN ('queued','uploading')".into(),
    };
    let items = cx.db.all(&format!("SELECT * FROM videos WHERE {filter} ORDER BY sort, id"), json!([]))?;
    let n = |st: &str| cx.db.val("SELECT COUNT(*) FROM videos WHERE status = ?", json!([st])).map(|v| i(&v));
    let (queued, done, failed, new) = (n("queued")?, n("done")?, n("failed")?, n("new")?);
    let (running, chosen, every, last) = (cx.setting("vid_running")? == "1", cx.setting("vid_page")?, gap(cx)?, cx.setting("vid_last_at")?);
    let dis = if pages.is_empty() { " disabled" } else { "" };
    let hidden = cx.hidden();

    let mut out = strip(cx)?;
    if pages.is_empty() {
        out += r#"<div class="card note"><p>Connect Facebook first (<a href="/settings#facebook">Settings</a>), so the fullstackpartner.com page shows up here. Your page (id 61596155216172) is preselected and appears here once connected. Video upload needs the <b>publish_video</b> permission, so press Reconnect once if you connected before.</p></div>"#;
    }
    out += &format!(r#"<section class="stats">{}{}{}{}</section>"#, stat(queued, "queued"), stat(done, "uploaded"), stat(failed, "failed"), stat(new, "waiting for you"));
    let mut opts: String = pages.iter().map(|p| {
        let sel = p["id"] == chosen.as_str() || (chosen.is_empty() && s(&p["name"]).to_lowercase().contains("fullstack"));
        format!(r#"<option value="{}"{}>{}</option>"#, h(&s(&p["id"])), if sel { " selected" } else { "" }, h(&s(&p["name"])))
    }).collect();
    if opts.is_empty() {
        opts = "<option>No pages yet</option>".into();
    }
    let gaps: String = [(5, "every 5 minutes"), (30, "every 30 minutes"), (60, "every hour"), (180, "every 3 hours"), (360, "every 6 hours"), (1440, "once a day")]
        .iter().map(|(m, l)| format!(r#"<option value="{m}"{}>{l}</option>"#, if every == *m { " selected" } else { "" })).collect();
    let next = if running && queued > 0 {
        let at = php::ts(&last).map_or("within 5 minutes".into(), |t| format!("about {} min from now", ((t + every * 60 - php::time()) / 60).max(0)));
        format!(" Next upload {at}, all {queued} done in about {}.", takes(cx, queued)?)
    } else {
        String::new()
    };
    let (tag, run, act) = if running { (r#"<span class="tag ok">running</span>"#, 0, "Stop uploading") } else { (r#"<span class="tag">stopped</span>"#, 1, "Start uploading") };
    out += &format!(r#"<div class="card"><h2>Upload videos {tag}</h2><p>Videos in <code>{}</code> are posted to the page one at a time. Title and text come from the project cards on fullstackpartner.com; edit them below before they go out.{next}</p><form method="post" action="/videos/settings" class="form">{hidden}<label>Page<select name="vid_page"{dis}>{opts}</select></label><label>Post one video<select name="vid_gap">{gaps}</select></label><div class="actions"><button class="primary" name="run" value="{run}"{dis}>{act}</button><button name="run" value="keep">Save</button></div></form></div>"#, h(&folder(cx)?));

    let chips: String = [("queued", "Queued"), ("new", "Waiting for you"), ("done", "Uploaded"), ("failed", "Failed"), ("skipped", "Skipped"), ("all", "All")]
        .iter().map(|(k, l)| format!(r#"<a class="chip{}" href="/videos?f={k}">{l}</a>"#, if f == *k { " on" } else { "" })).collect();
    let all = if f == "new" && !items.is_empty() { format!(r#"<form method="post" action="/videos/queue-all">{hidden}<button>Queue all {}</button></form>"#, items.len()) } else { String::new() };
    out += &format!(r#"<div class="toolbar"><div class="chips">{chips}</div>{all}</div>"#);
    if items.is_empty() {
        out += r#"<div class="empty">Nothing here.</div>"#;
    }
    for v in &items {
        let t = |k: &str| h(&s(&v[k]));
        let st = s(&v["status"]);
        let tag = match st.as_str() {
            "done" => format!(r#"<span class="tag ok">Uploaded {}</span>"#, ago(&s(&v["uploaded_at"]))),
            "failed" => r#"<span class="tag warn">Failed</span>"#.into(),
            "uploading" => r#"<span class="tag new">Uploading</span>"#.into(),
            "queued" => r#"<span class="tag">Queued</span>"#.into(),
            "skipped" => r#"<span class="tag">Skipped</span>"#.into(),
            _ => r#"<span class="tag warn">Not queued</span>"#.into(),
        };
        out += &format!(r#"<article class="post"><div class="meta"><b>{}</b> {tag} <a href="https://fullstackpartner.com/media/{}" target="_blank" rel="noopener">preview</a>"#, t("file"), raw(&s(&v["file"])));
        if yes(&v["fb_id"]) {
            out += &format!(r#" <a href="https://www.facebook.com/{}" target="_blank" rel="noopener">open on Facebook</a>"#, t("fb_id"));
        }
        out += "</div>";
        if yes(&v["error"]) {
            out += &format!(r#"<div class="ai err">Facebook: {}</div>"#, t("error"));
        }
        out += &(if st == "done" {
            format!(r#"<p><b>{}</b></p><div class="text clamp">{}</div>"#, t("title"), t("description").replace('\n', "<br />\n"))
        } else {
            let mut btns = String::new();
            if st != "uploading" {
                btns = format!(r#"<button name="status" value="queued" class="primary">{}</button>"#, if st == "queued" { "Save" } else { "Save + queue" });
                if st != "skipped" {
                    btns += r#"<button name="status" value="skipped">Skip</button>"#;
                }
                if !pages.is_empty() {
                    btns += r#"<button name="now" value="1" data-confirm="Upload this video to Facebook right now?">Upload now</button>"#;
                }
            }
            format!(r#"<form method="post" action="/videos/save" class="form">{hidden}<input type="hidden" name="id" value="{}"><label>Title<input name="title" maxlength="255" value="{}"></label><label>Text<textarea name="description" rows="6">{}</textarea></label><div class="actions">{btns}</div></form>"#, i(&v["id"]), t("title"), t("description"))
        } + "</article>");
    }
    layout(cx, "Videos", "/videos", &out)
}
