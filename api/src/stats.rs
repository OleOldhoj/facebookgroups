//! Group statistics: groupstats.fullstackpartner.com, and /stats on the dashboard. The owner sees their groups, everybody else an example.
//! Members come from the group header the plugin reads (one snapshot a day); posts count on the day the plugin first saw them,
//! because Facebook shows no date a machine can read.
use crate::views::flash;
use crate::{Core, Cx, ago, crc32, enc, h, raw};
use smallweb::*;
use std::collections::HashMap;
use std::fmt::Write;

const DAYS: usize = 30;
const PLUGIN: &str = "1.4.0";
type Series = Vec<Option<i64>>;

struct Group {
    id: String,
    name: String,
    url: String,
    privacy: String,
    members: Option<i64>,
    member_days: Series,
    post_days: Vec<i64>,
    posts7: i64,
    before7: i64,
    authors: i64,
    leads: i64,
    spam: i64,
    last_post: String,
}
struct Page {
    id: String,
    name: String,
    url: String,
    own: bool,
    followers: Option<i64>,
    likes: Option<i64>,
    follower_days: Series,
    like_days: Series,
    last_scan: String,
}
/// Name, posts, and in how many groups.
struct Author(String, i64, i64);
struct Post {
    author: String,
    text: String,
    url: String,
    at: String,
    category: String,
}
pub struct Stats {
    demo: bool,
    days: Vec<String>,
    groups: Vec<Group>,
    pages: Vec<Page>,
    authors: Vec<Author>,
    categories: Vec<(String, i64)>,
    plugin_seen: String,
    posts: Vec<Post>,
}

fn days() -> Vec<String> {
    (0..DAYS as i64).rev().map(|n| date("Y-m-d", php::time() - n * 86400)).collect()
}
fn count(v: &Value) -> Option<i64> {
    (!v.is_null()).then(|| i(v))
}

type Snaps = HashMap<String, Vec<(String, i64)>>;
/// The last known number on every day.
fn carry(snaps: &Snaps, id: &str, days: &[String]) -> Series {
    let known = snaps.get(id).map_or(&[][..], Vec::as_slice);
    days.iter().map(|d| known.iter().rev().find(|(day, _)| day <= d).map(|(_, n)| *n)).collect()
}
fn snaps(c: &Core, id: &str, what: &str, table: &str) -> R<Snaps> {
    let mut out = Snaps::new();
    for r in c.db.all(&format!("SELECT {id} id, day, {what} n FROM {table} WHERE {what} IS NOT NULL ORDER BY day"), json!([]))? {
        out.entry(s(&r["id"])).or_default().push((s(&r["day"]), i(&r["n"])));
    }
    Ok(out)
}

pub fn real(c: &Core) -> R<Stats> {
    let days = days();
    let from = format!("{} 00:00:00", days[0]);
    let back = |n: i64| date("Y-m-d", php::time() - n * 86400) + " 00:00:00";
    let (from7, from14) = (back(6), back(13));
    let by_group = |sql: &str, args: Value| -> R<HashMap<String, Value>> { Ok(c.db.all(sql, args)?.into_iter().map(|r| (s(&r["source_id"]), r)).collect()) };

    let mut per: HashMap<(String, String), i64> = HashMap::new();
    for r in c.db.all("SELECT source_id, substr(captured_at, 1, 10) d, COUNT(*) n FROM posts WHERE source = 'group' AND captured_at >= ? GROUP BY source_id, d", json!([from]))? {
        per.insert((s(&r["source_id"]), s(&r["d"])), i(&r["n"]));
    }
    let sums = by_group("SELECT source_id, COUNT(DISTINCT NULLIF(author, '')) authors,
        SUM(ai_category IN ('lead', 'opportunity')) leads, SUM(ai_category IN ('spam', 'rule_violation')) spam,
        SUM(captured_at >= ?) p7, SUM(captured_at >= ? AND captured_at < ?) before7
        FROM posts WHERE source = 'group' AND captured_at >= ? GROUP BY source_id", json!([from7, from14, from7, from]))?;
    let last = by_group("SELECT source_id, MAX(captured_at) m FROM posts WHERE source = 'group' GROUP BY source_id", json!([]))?;
    let members = snaps(c, "group_id", "members", "group_stats")?;
    let groups = c.db.all("SELECT * FROM groups ORDER BY name", json!([]))?.iter().map(|g| {
        let id = s(&g["id"]);
        let n = |k: &str| sums.get(&id).map_or(0, |r| i(&r[k]));
        Group {
            name: if yes(&g["name"]) { s(&g["name"]) } else { id.clone() },
            url: s(&g["url"]),
            privacy: s(&g["privacy"]),
            members: count(&g["members"]),
            member_days: carry(&members, &id, &days),
            post_days: days.iter().map(|d| per.get(&(id.clone(), d.clone())).copied().unwrap_or(0)).collect(),
            posts7: n("p7"),
            before7: n("before7"),
            authors: n("authors"),
            leads: n("leads"),
            spam: n("spam"),
            last_post: last.get(&id).map_or(String::new(), |r| s(&r["m"])),
            id,
        }
    }).collect();

    let (followers, likes) = (snaps(c, "page_id", "followers", "page_stats")?, snaps(c, "page_id", "likes", "page_stats")?);
    let pages = c.db.all("SELECT * FROM tracked_pages ORDER BY name", json!([]))?.iter().map(|p| {
        let id = s(&p["id"]);
        Page {
            name: if yes(&p["name"]) { s(&p["name"]) } else { id.clone() },
            url: s(&p["url"]),
            own: p["kind"] == "own",
            followers: count(&p["followers"]),
            likes: count(&p["likes"]),
            follower_days: carry(&followers, &id, &days),
            like_days: carry(&likes, &id, &days),
            last_scan: s(&p["last_scan_at"]),
            id,
        }
    }).collect();
    let authors = c.db.all("SELECT author, COUNT(*) n, COUNT(DISTINCT source_id) g FROM posts
        WHERE source = 'group' AND captured_at >= ? AND author != '' GROUP BY author ORDER BY n DESC LIMIT 10", json!([from]))?;
    let categories = c.db.all("SELECT COALESCE(ai_category, 'not reviewed') c, COUNT(*) n FROM posts
        WHERE source = 'group' AND captured_at >= ? GROUP BY c ORDER BY n DESC", json!([from]))?;
    Ok(Stats {
        demo: false,
        days,
        groups,
        pages,
        authors: authors.iter().map(|a| Author(s(&a["author"]), i(&a["n"]), i(&a["g"]))).collect(),
        categories: categories.iter().map(|r| (s(&r["c"]), i(&r["n"]))).collect(),
        plugin_seen: c.setting("ext_last_seen")?,
        posts: vec![],
    })
}

/// PHP's mt_rand, so the example keeps the numbers it always had.
struct Dice([u32; 624], usize);
impl Dice {
    fn new(seed: u32) -> Self {
        let mut s = [seed; 624];
        for n in 1..624 {
            s[n] = 1_812_433_253u32.wrapping_mul(s[n - 1] ^ (s[n - 1] >> 30)).wrapping_add(n as u32);
        }
        Self(s, 624)
    }
    fn next(&mut self) -> u32 {
        if self.1 == 624 {
            for n in 0..624 {
                let y = (self.0[n] & 0x8000_0000) | (self.0[(n + 1) % 624] & 0x7fff_ffff);
                self.0[n] = self.0[(n + 397) % 624] ^ (y >> 1) ^ ((y & 1) * 0x9908_b0df);
            }
            self.1 = 0;
        }
        let mut y = self.0[self.1];
        self.1 += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }
    /// From `a` to `b`, both included.
    fn roll(&mut self, a: i64, b: i64) -> i64 {
        let n = (b - a + 1) as u32;
        let mut r = self.next();
        if n.is_power_of_two() {
            return a + i64::from(r & (n - 1));
        }
        let most = u32::MAX - (u32::MAX % n) - 1;
        while r > most {
            r = self.next();
        }
        a + i64::from(r % n)
    }
}

/// The example: 12 groups and 8 pages, the same numbers on every visit.
pub fn demo() -> Stats {
    let mut dice = Dice::new(4207);
    let (days, now) = (days(), php::time());
    let at = |ago: i64| date("Y-m-d H:i:s", now - ago);
    let start = |n: i64, growth: f64| n as f64 / (1.0 + growth).powf(DAYS as f64);
    let mut groups = vec![];
    for (n, (name, privacy, size)) in [
        ("Cebu Small Business Owners", "public", 48200), ("Remote Jobs Philippines", "public", 131_500), ("Copenhagen Startup Network", "private", 9400),
        ("Freelance Web Developers DK", "private", 6120), ("PHP & Laravel Developers", "public", 72300), ("Iværksættere i Danmark", "private", 22800),
        ("Digital Marketing Asia", "public", 58900), ("Real Estate Cebu Buy and Sell", "public", 204_000), ("SaaS Founders Europe", "private", 15300),
        ("Flutter Developers", "public", 96100), ("Expats in Mactan", "private", 11700), ("No-Code Builders", "public", 33600),
    ].into_iter().enumerate() {
        let growth = dice.roll(-5, 40) as f64 / 10000.0; // a day
        let busy = ((size as f64).sqrt() / dice.roll(18, 40) as f64).round().max(1.0);
        let mut members = start(size, growth).round();
        let (mut member_days, mut post_days) = (vec![], vec![]);
        for d in &days {
            members = (members * (1.0 + growth + dice.roll(-8, 8) as f64 / 100_000.0)).round();
            member_days.push(Some(members as i64));
            let part = if php::redate("N", d) >= "6".to_string() { 0.6 } else { 1.1 };
            post_days.push((busy * part * dice.roll(40, 160) as f64 / 100.0).round() as i64);
        }
        let sum = |from: usize, to: usize| post_days[DAYS - from..DAYS - to].iter().sum::<i64>();
        let (posts7, before7, all) = (sum(7, 0), sum(14, 7), sum(DAYS, 0));
        // The order of the rolls matters.
        let (authors, leads) = ((all as f64 * dice.roll(45, 75) as f64 / 100.0).round() as i64, dice.roll(0, busy as i64 * 2));
        let (spam, last) = (dice.roll(0, (busy * 1.5).ceil() as i64), dice.roll(600, 30000));
        dice.roll(600, 20000);
        groups.push(Group {
            id: format!("demo-{}", n + 1), name: name.into(), url: String::new(), privacy: privacy.into(), members: Some(members as i64), member_days, post_days,
            posts7, before7, authors, leads, spam, last_post: at(last),
        });
    }
    let total = groups.iter().flat_map(|g| &g.post_days).sum::<i64>() as f64;
    let people = ["Maria Santos", "Jens Holm", "Ana Reyes", "Mikkel Lund", "John Cruz", "Sofie Berg", "Mark Villanueva", "Lars Nielsen", "Grace Tan", "Peter Kragh", "Joy Ramos", "Emil Sørensen"];
    let mut authors: Vec<Author> = people.iter().enumerate().map(|(k, p)| {
        let n = (46.0 / (k as f64 + 1.4)).round() as i64 + dice.roll(0, 3);
        Author((*p).into(), n.max(3), dice.roll(1, 5))
    }).collect();
    authors.sort_by_key(|a| -a.1);
    let mut categories: Vec<(String, i64)> = [("question", 0.31), ("discussion", 0.22), ("lead", 0.12), ("promotion", 0.14), ("job", 0.09), ("spam", 0.07), ("news", 0.05)].iter().map(|(c, p)| ((*c).into(), (total * p) as i64)).collect();
    categories.sort_by_key(|c| -c.1);
    let posts = [
        ("question", "Anyone know a good accountant who works with small businesses? Need help with quarterly filing."),
        ("lead", "Looking for a developer to build a booking site for our resort. Budget ready, please send portfolio."),
        ("discussion", "What tools are you all using for invoicing this year? We are moving away from spreadsheets."),
        ("job", "Hiring: part-time virtual assistant, 20 h/week, remote. Comment below or DM."),
        ("spam", "Earn 5000 a day from home, no experience!!! Click the link in my profile."),
        ("lead", "Need someone to fix our Facebook ads, they stopped converting last month. Who can help?"),
    ].iter().enumerate().map(|(k, (c, t))| Post { author: people[k * 2].into(), text: (*t).into(), url: String::new(), at: at((k as i64 + 1) * 4100), category: (*c).into() }).collect();
    let mut pages = vec![];
    for (n, (name, own, size)) in [
        ("Full Stack Partner", true, 2400), ("Bubble Laundry Cebu", true, 8900), ("Calma Massage", true, 1350), ("Cebu Business Week", false, 64000),
        ("Startup Digest DK", false, 21700), ("Laravel News", false, 182_000), ("Flutter Community", false, 97500), ("Visit Cebu", false, 410_000),
    ].into_iter().enumerate() {
        let growth = dice.roll(if own { 10 } else { -3 }, 60) as f64 / 10000.0;
        let mut now = start(size, growth);
        let (mut follower_days, mut like_days) = (vec![], vec![]);
        for _ in &days {
            now *= 1.0 + growth + dice.roll(-5, 5) as f64 / 100_000.0;
            follower_days.push(Some(now.round() as i64));
            like_days.push(Some((now * 0.82).round() as i64));
        }
        pages.push(Page {
            id: format!("demo-page-{}", n + 1), name: name.into(), url: String::new(), own, followers: follower_days[DAYS - 1], likes: like_days[DAYS - 1],
            follower_days, like_days, last_scan: at(dice.roll(900, 40000)),
        });
    }
    Stats { demo: true, days, groups, pages, authors, categories, plugin_seen: String::new(), posts }
}

fn thousands(n: i64) -> String {
    php::number_format(n as f64, 0)
}
fn short(n: i64) -> String {
    let one = |x: f64| php::number_format(x, 1).trim_end_matches('0').trim_end_matches('.').to_string();
    match n.abs() {
        1_000_000.. => one(n as f64 / 1e6) + "M",
        10_000.. => one(n as f64 / 1e3) + "K",
        _ => thousands(n),
    }
}
fn maybe(n: Option<i64>) -> String {
    n.map_or("–".into(), short)
}
fn change(d: Option<i64>) -> String {
    match d {
        None => r#"<span class="muted">–</span>"#.into(),
        Some(0) => r#"<span class="muted">0</span>"#.into(),
        Some(d) => format!(r#"<span class="{}">{}{}</span>"#, if d > 0 { "up" } else { "down" }, if d > 0 { "+" } else { "−" }, short(d.abs())),
    }
}
/// Change over the last `n` days, or since the first snapshot when that is later.
fn delta(days: &Series, n: usize) -> Option<i64> {
    let last = days.len() - 1;
    let then = days[last.saturating_sub(n)..last].iter().flatten().next()?;
    Some(days[last]? - then)
}
/// Adds up; a day nobody knows stays unknown.
fn total<'a>(all: impl Iterator<Item = &'a Series>) -> Series {
    all.fold(vec![None; DAYS], |sum, one| sum.iter().zip(one).map(|(a, b)| if a.is_none() && b.is_none() { None } else { Some(a.unwrap_or(0) + b.unwrap_or(0)) }).collect())
}
fn one(x: f64) -> f64 {
    php::round(x, 1)
}
const W: f64 = 640.0;
const H: f64 = 160.0;

fn bars(days: &[String], vals: &[i64], label: &str) -> String {
    let max = vals.iter().max().map_or(1, |m| *m.max(&1)) as f64;
    let (n, width) = (vals.len(), W / vals.len() as f64);
    let mut out = format!(r#"<svg class="chart" viewBox="0 0 640 182" role="img" aria-label="{label}">"#);
    for (part, y) in [(0.5, 80), (1.0, 0)] {
        let _ = write!(out, r#"<line x1="0" x2="640" y1="{y}" y2="{y}" class="grid"/><text x="0" y="{}" class="ax">{}</text>"#, y + 11, short((max * part).round() as i64));
    }
    for (k, v) in vals.iter().enumerate() {
        let high = if *v > 0 { (H * *v as f64 / max).max(2.0) } else { 0.0 };
        let _ = write!(out, r#"<rect x="{}" y="{}" width="{}" height="{}" rx="2" class="bar"><title>{}: {v}</title></rect>"#, one(k as f64 * width + 1.5), one(H - high), one(width - 3.0), one(high), php::redate("D j M", &days[k]));
    }
    out += r#"<line x1="0" x2="640" y1="160" y2="160" class="base"/>"#;
    for (k, x, anchor) in [(0, 0.0, "start"), (n / 2, (n / 2) as f64 * width + width / 2.0, "middle"), (n - 1, W, "end")] {
        let _ = write!(out, r#"<text x="{}" y="176" text-anchor="{anchor}" class="ax">{}</text>"#, one(x), php::redate("j M", &days[k]));
    }
    out + "</svg>"
}

fn line(days: &[String], vals: &Series, label: &str) -> String {
    let known: Vec<(usize, i64)> = vals.iter().enumerate().filter_map(|(k, v)| Some((k, (*v)?))).collect();
    if known.len() < 2 {
        return r#"<div class="empty small">Member counts appear after the extension has visited your groups on two different days.</div>"#.into();
    }
    let (min, max) = known.iter().fold((f64::MAX, f64::MIN), |(a, b), (_, v)| (a.min(*v as f64), b.max(*v as f64)));
    let pad = ((max - min) * 0.15).max(1.0);
    let (lo, hi) = ((min - pad).max(0.0), max + pad);
    let xy: Vec<(f64, f64, usize, i64)> = known.iter().map(|(k, v)| (one(*k as f64 * W / (vals.len() - 1) as f64), one(H - H * (*v as f64 - lo) / (hi - lo)), *k, *v)).collect();
    let points = xy.iter().map(|p| format!("{},{}", p.0, p.1)).collect::<Vec<_>>().join(" ");
    let (first, last) = (xy[0], xy[xy.len() - 1]);
    let day = |k: usize| php::redate("j M", &days[k]);
    let mut out = format!(r#"<svg class="chart" viewBox="0 0 640 182" role="img" aria-label="{label}"><polygon points="{},160 {points} {},160" class="area"/><polyline points="{points}" class="line"/><circle cx="{1}" cy="{}" r="4" class="dot"/><text x="{}" y="{}" text-anchor="end" class="ax strong">{}</text><text x="0" y="176" class="ax">{}</text><text x="640" y="176" text-anchor="end" class="ax">{}</text>"#,
        first.0, last.0, last.1, one(last.0 - 8.0), one((last.1 - 10.0).max(12.0)), short(last.3), day(0), day(days.len() - 1));
    for (x, y, k, v) in &xy {
        let _ = write!(out, r#"<circle cx="{x}" cy="{y}" r="6" class="hit"><title>{}: {} members</title></circle>"#, php::redate("D j M", &days[*k]), thousands(*v));
    }
    out + "</svg>"
}

/// The last 14 days, small.
fn spark(vals: &[i64]) -> String {
    let vals = &vals[vals.len() - 14..];
    let max = vals.iter().max().map_or(1, |m| *m.max(&1)) as f64;
    let mut out = String::from(r#"<svg class="spark" viewBox="0 0 70 20" aria-hidden="true">"#);
    for (k, v) in vals.iter().enumerate() {
        let high = if *v > 0 { (20.0 * *v as f64 / max).max(1.5) } else { 0.0 };
        let _ = write!(out, r#"<rect x="{}" y="{}" width="3.6" height="{}"/>"#, k * 5, one(20.0 - high), one(high));
    }
    out + "</svg>"
}

fn tile(label: &str, value: &str, sub: &str) -> String {
    format!(r#"<div class="tile"><div class="tl">{label}</div><div class="tv">{value}</div><div class="ts">{sub}</div></div>"#)
}
fn seen(at: &str, never: &str) -> String {
    if at.is_empty() { never.into() } else { ago(at) }
}
fn mine(own: bool) -> &'static str {
    if own { r#"<span class="tag ok">yours</span>"# } else { r#"<span class="tag">followed</span>"# }
}
fn number(n: i64, shown: &str) -> String {
    format!(r#"<td class="num" data-v="{n}">{shown}</td>"#)
}
fn grey0(n: i64) -> String {
    if n == 0 { r#"<span class="muted">0</span>"#.into() } else { n.to_string() }
}

struct Place {
    base: &'static str,
    home: &'static str,
}
fn place(cx: &Cx) -> Place {
    if cx.stats_host { Place { base: "", home: "/" } } else { Place { base: "/stats", home: "/stats" } }
}
fn back(cx: &Cx, d: &Stats) -> String {
    let p = place(cx);
    if d.demo && cx.admin { format!("{}/demo", p.base) } else { p.home.into() }
}

fn layout(cx: &mut Cx, title: &str, demo: bool, body: &str) -> R {
    let Place { base, home } = place(cx);
    let right = match (demo, cx.admin) {
        (true, true) => format!(r#"<a class="btn" href="{home}">Your groups</a>"#),
        (true, false) => String::new(),
        _ => format!(r#"<a class="btn" href="{}">Posts dashboard</a><a class="btn" href="{base}/demo">Example</a>"#, if cx.stats_host { "https://groupdash.fullstackpartner.com/" } else { "/" }),
    };
    let flash = flash(&cx.take_flash());
    let note = if demo {
        let more = if cx.admin { format!(r#"Your own numbers are on <a href="{home}">Your groups</a>."#) } else { "The owner logs in to see their own groups.".into() };
        format!(r#"<div class="card note demo-note"><b>Example data.</b> This is what the dashboard looks like with 12 groups and 8 pages. {more}</div>"#)
    } else {
        String::new()
    };
    Ok(html(format!(r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{} | Group Stats</title><meta name="description" content="Member growth, activity and top posters across all your groups."><link rel="icon" href="/assets/icon.svg"><link rel="stylesheet" href="/assets/app.css?v=2"><link rel="stylesheet" href="/assets/stats.css?v=5"></head><body><header class="top"><div class="wrap"><a class="brand" href="{home}"><img src="/assets/icon.svg" alt=""> Group Stats</a><nav></nav><div class="actions">{right}</div></div></header><main class="wrap">{flash}{note}{body}</main><script src="/assets/stats.js?v=4"></script></body></html>"#, h(title))))
}

pub fn overview(cx: &mut Cx, mut d: Stats) -> R {
    let base = place(cx).base;
    if d.groups.is_empty() && d.pages.is_empty() {
        let out = plugin(cx, true)? + &format!(r#"<p class="center"><a class="btn" href="{base}/demo">See what it looks like with 12 groups and 8 pages</a></p>"#);
        return layout(cx, "Overview", d.demo, &out);
    }
    let (members, followers) = (total(d.groups.iter().map(|g| &g.member_days)), total(d.pages.iter().map(|p| &p.follower_days)));
    let sum = |f: fn(&Group) -> i64| d.groups.iter().map(f).sum::<i64>();
    let (week, before, leads) = (sum(|g| g.posts7), sum(|g| g.before7), sum(|g| g.leads));
    let known = d.groups.iter().any(|g| g.members.is_some());
    let (all_f, own) = (d.pages.iter().filter_map(|p| p.followers).sum::<i64>(), d.pages.iter().filter(|p| p.own).count());
    let month = |s: &Series| change(delta(s, DAYS - 1)) + " in 30 days";
    let none = ("–".to_string(), "not recorded yet".to_string());
    let (m, m_sub) = if known { (short(sum(|g| g.members.unwrap_or(0))), month(&members)) } else { none.clone() };
    let (f, f_sub) = if all_f > 0 { (short(all_f), month(&followers)) } else { none };

    let mut out = if d.demo { String::new() } else { plugin(cx, false)? };
    out += &format!(r#"<div class="head"><h1>All your groups and pages</h1><span class="muted">Last {DAYS} days{}</span></div><div class="tiles">"#, if d.plugin_seen.is_empty() { String::new() } else { format!(" · extension last seen {}", ago(&d.plugin_seen)) });
    out += &tile("Groups", &d.groups.len().to_string(), &format!("{} active this week", d.groups.iter().filter(|g| g.posts7 > 0).count()));
    out += &tile("Members, all groups", &m, &m_sub);
    out += &tile("Posts this week", &thousands(week), &if before > 0 { change(Some(week - before)) + " vs last week" } else { "last 7 days".into() });
    out += &tile("Leads found", &thousands(leads), "posts flagged by AI");
    out += &tile("Pages", &d.pages.len().to_string(), &format!("{own} yours, {} followed", d.pages.len() - own));
    out += &(tile("Followers, all pages", &f, &f_sub) + "</div>");
    if !d.groups.is_empty() {
        out += &groups_html(&mut d, &members, base);
    }
    if !d.pages.is_empty() {
        out += &pages_html(&mut d, &followers, base);
    }
    layout(cx, "Overview", d.demo, &out)
}

fn groups_html(d: &mut Stats, members: &Series, base: &str) -> String {
    let posts: Vec<i64> = (0..DAYS).map(|k| d.groups.iter().map(|g| g.post_days[k]).sum()).collect();
    d.groups.sort_by_key(|g| (-g.posts7, -g.members.unwrap_or(0)));
    let n = d.groups.len();
    let mut out = format!(r#"<h2 class="h">Groups <span class="muted">{n}</span></h2><div class="grid2"><section class="card"><h2>Posts per day</h2><p class="muted">Counted on the day the extension first saw them.</p>{}</section><section class="card"><h2>Members, all groups</h2><p class="muted">From the member count in each group's header.</p>{}</section></div>"#, bars(&d.days, &posts, "Posts per day, all groups"), line(&d.days, members, "Total members over time"));
    // stats.js sorts it.
    out += &format!(r#"<section class="card"><h2>Every group <span class="muted">{n} · click a column to sort</span></h2><div class="table"><table class="sortable"><thead><tr><th data-t="s">Group</th><th data-t="n" class="num">Members</th><th data-t="n" class="num">7 days</th><th data-t="n" class="num">30 days</th><th data-t="n" class="num">Posts 7d</th><th>Last 14 days</th><th data-t="n" class="num">Posters 30d</th><th data-t="n" class="num">Leads</th><th data-t="n" class="num">Spam</th><th data-t="n">Last post</th></tr></thead><tbody>"#);
    for g in &d.groups {
        let (d7, d30) = (delta(&g.member_days, 7), delta(&g.member_days, DAYS - 1));
        let tag = if g.privacy.is_empty() { String::new() } else { format!(r#" <span class="tag">{}</span>"#, h(&g.privacy)) };
        out += &format!(r#"<tr><td data-v="{}"><a href="{base}/group/{}">{}</a>{tag}</td>"#, h(&g.name.to_lowercase()), enc(&g.id), h(&g.name));
        out += &[number(g.members.unwrap_or(0), &maybe(g.members)), number(d7.unwrap_or(0), &change(d7)), number(d30.unwrap_or(0), &change(d30)), number(g.posts7, &g.posts7.to_string()), format!("<td>{}</td>", spark(&g.post_days)),
            number(g.authors, &g.authors.to_string()), number(g.leads, &grey0(g.leads)), number(g.spam, &grey0(g.spam))].concat();
        out += &format!(r#"<td class="muted" data-v="{}">{}</td></tr>"#, php::ts(&g.last_post).unwrap_or(0), seen(&g.last_post, "none yet"));
    }
    out + r#"</tbody></table></div></section><div class="grid2">"# + &authors(&d.authors, "Top posters across your groups", false) + &categories(&d.categories) + "</div>"
}

fn pages_html(d: &mut Stats, followers: &Series, base: &str) -> String {
    let n = d.pages.len();
    let mut growth: Vec<Author> = d.pages.iter().filter_map(|p| Some(Author(p.name.clone(), delta(&p.follower_days, DAYS - 1)?, 0))).filter(|a| a.1 > 0).collect();
    growth.sort_by_key(|a| -a.1);
    growth.truncate(8);
    let mut out = format!(r#"<h2 class="h">Pages <span class="muted">{n}</span></h2><div class="grid2"><section class="card"><h2>Followers, all pages</h2><p class="muted">From the follower count in each page's header.</p>{}</section>{}</div>"#, line(&d.days, followers, "Total followers over time"), authors(&growth, "Most new followers, 30 days", true));
    out += &format!(r#"<section class="card"><h2>Every page <span class="muted">{n} · click a column to sort</span></h2><div class="table"><table class="sortable"><thead><tr><th data-t="s">Page</th><th data-t="n" class="num">Followers</th><th data-t="n" class="num">7 days</th><th data-t="n" class="num">30 days</th><th data-t="n" class="num">Likes</th><th data-t="n">Last scanned</th></tr></thead><tbody>"#);
    d.pages.sort_by_key(|p| (!p.own, -p.followers.unwrap_or(0)));
    for p in &d.pages {
        let (d7, d30) = (delta(&p.follower_days, 7), delta(&p.follower_days, DAYS - 1));
        out += &format!(r#"<tr><td data-v="{}"><a href="{base}/page/{}">{}</a> {}</td>"#, h(&p.name.to_lowercase()), raw(&p.id), h(&p.name), mine(p.own));
        out += &[number(p.followers.unwrap_or(0), &maybe(p.followers)), number(d7.unwrap_or(0), &change(d7)), number(d30.unwrap_or(0), &change(d30)), number(p.likes.unwrap_or(0), &maybe(p.likes))].concat();
        out += &format!(r#"<td class="muted" data-v="{}">{}</td></tr>"#, php::ts(&p.last_scan).unwrap_or(0), seen(&p.last_scan, "not yet"));
    }
    out + "</tbody></table></div></section>"
}

fn missing(cx: &mut Cx, d: &Stats, what: &str) -> R {
    let body = format!(r#"<div class="empty">That {what} is not in your list. <a href="{}">Back</a></div>"#, place(cx).home);
    Ok(layout(cx, "Not found", d.demo, &body)?.status(404))
}
fn on_facebook(url: &str) -> String {
    if url.is_empty() { String::new() } else { format!(r#" <a class="btn small" href="{}" target="_blank" rel="noopener">Open on Facebook</a>"#, h(url)) }
}

pub fn page(cx: &mut Cx, id: &str, d: Stats) -> R {
    let Some(p) = d.pages.iter().find(|p| p.id == id) else { return missing(cx, &d, "page") };
    let month = |s: &Series| change(delta(s, DAYS - 1)) + " in 30 days";
    let mut out = format!(r#"<p><a href="{}">← All groups and pages</a></p><div class="head"><h1>{}</h1>{}{}</div><div class="tiles">"#, back(cx, &d), h(&p.name), mine(p.own), on_facebook(&p.url));
    out += &[tile("Followers", &maybe(p.followers), &month(&p.follower_days)), tile("This week", &change(delta(&p.follower_days, 7)), "new followers"), tile("Likes", &maybe(p.likes), &month(&p.like_days)), tile("Last scanned", &seen(&p.last_scan, "not yet"), "by the Chrome plugin")].concat();
    out += &format!(r#"</div><div class="grid2"><section class="card"><h2>Followers</h2>{}</section><section class="card"><h2>Likes</h2>{}</section></div>"#, line(&d.days, &p.follower_days, "Followers over time"), line(&d.days, &p.like_days, "Likes over time"));
    if p.own {
        out += r#"<div class="card note">Reach, impressions and post engagement for pages you run need Facebook's page insights, which only work with your own Facebook app connected on the posts dashboard.</div>"#;
    }
    layout(cx, &p.name, d.demo, &out)
}

/// The plugin is the only way to read groups. stats.js shows #plugin-missing when it is not in this browser, otherwise #plugin-ok.
fn plugin(c: &Core, no_groups: bool) -> R<String> {
    let store = c.conf("CHROME_STORE_URL")?;
    let steps = r#"<ol class="steps"><li><a class="btn primary" href="/extension.zip">Download the plugin</a> and unzip it.</li><li>Open <code>chrome://extensions</code>, turn on <b>Developer mode</b> (top right).</li><li>Click <b>Load unpacked</b> and pick the unzipped folder.</li><li>Come back to this page and press <b>Scan now</b>. It finds all your groups and pages by itself.</li></ol>"#;
    let how = if store.is_empty() { steps.into() } else {
        format!(r#"<p><a class="btn primary big" href="{}" target="_blank" rel="noopener">Add to Chrome</a></p><ol class="steps"><li>Click <b>Add to Chrome</b>, then <b>Add extension</b>.</li><li>Come back to this page. The plugin connects to your account by itself.</li><li>Press <b>Scan now</b>. It finds all your groups and pages.</li></ol><details><summary class="muted">Install without the Chrome Web Store</summary>{steps}</details>"#, h(&store))
    };
    let (need, hide) = if no_groups { (r#" data-nogroups="1""#, "") } else { ("", " hidden") };
    Ok(format!(r#"<section class="card plugin" id="plugin" data-need="{PLUGIN}"{need}><div id="plugin-missing"{hide}><div class="plugin-grid"><div><h1>Install the Chrome plugin</h1><p>Facebook does not let any website read groups, not even with Login with Facebook. A small Chrome plugin reads your groups and pages while you are logged in to Facebook and sends the numbers here. It only reads: it never posts, likes or comments.</p>{how}<p class="muted">After the first scan it updates by itself once a day while Chrome is open.</p></div><video class="howto" src="/assets/howto.mp4?v=2" poster="/assets/howto.jpg?v=2" controls playsinline preload="none"></video></div></div><div id="plugin-old" hidden><b>Your plugin is out of date.</b> <a href="/extension.zip">Download the new version</a>, remove the old one in <code>chrome://extensions</code> and load the new folder.</div><div id="plugin-ok" hidden><div class="plugin-row"><span class="tag ok">Plugin installed</span> <span id="plugin-status" class="muted"></span><span class="grow"></span><button id="btn-scan" type="button" class="primary">Scan now</button></div></div></section>"#))
}

fn authors(all: &[Author], title: &str, plus: bool) -> String {
    let mut out = format!(r#"<section class="card"><h2>{title}</h2>"#);
    let Some(first) = all.first() else { return out + &format!(r#"<div class="empty small">No posts in the last {DAYS} days.</div></section>"#) };
    let max = first.1.max(1) as f64;
    out += r#"<ol class="hbars">"#;
    for Author(name, n, groups) in all {
        let wide = if *groups > 1 { format!(r#" <span class="muted">in {groups} groups</span>"#) } else { String::new() };
        out += &format!(r#"<li><span class="hl">{}{wide}</span><span class="hb"><i style="width:{}%"></i></span><span class="hn">{}</span></li>"#, h(name), (100.0 * *n as f64 / max).round(), if plus { format!("+{}", short(*n)) } else { n.to_string() });
    }
    out + "</ol></section>"
}

fn categories(all: &[(String, i64)]) -> String {
    let mut out = String::from(r#"<section class="card"><h2>What people post about</h2><p class="muted">AI review of each post (needs the Claude key on the posts dashboard).</p>"#);
    let Some(max) = all.iter().map(|c| c.1).max() else { return out + r#"<div class="empty small">Nothing reviewed yet.</div></section>"# };
    let total = all.iter().map(|c| c.1).sum::<i64>().max(1) as f64;
    out += r#"<ol class="hbars">"#;
    for (name, n) in all {
        out += &format!(r#"<li><span class="hl">{}</span><span class="hb"><i style="width:{}%"></i></span><span class="hn">{}%</span></li>"#, h(&view::ucfirst(&name.replace('_', " "))), (100.0 * *n as f64 / max.max(1) as f64).round(), (100.0 * *n as f64 / total).round());
    }
    out + "</ol></section>"
}

/// At most `n` columns wide; Asian letters and emoji take two.
fn narrow(text: &str, n: usize) -> String {
    let wide = |c: char| if matches!(c as u32, 0x1100..=0x115f | 0x2e80..=0x303e | 0x3041..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1f64f | 0x1f900..=0x1f9ff | 0x20000..=0x3fffd) { 2 } else { 1 };
    if text.chars().map(wide).sum::<usize>() <= n {
        return text.into();
    }
    let mut left = n - 1;
    text.chars().take_while(|c| left.checked_sub(wide(*c)).map(|l| left = l).is_some()).collect::<String>() + "…"
}

pub fn group(cx: &mut Cx, id: &str, d: Stats) -> R {
    let Some(g) = d.groups.iter().find(|g| g.id == id) else { return missing(cx, &d, "group") };
    let (posts, top) = if d.demo {
        let mut dice = Dice::new(crc32(id.as_bytes()));
        let mut top: Vec<Author> = d.authors.iter().take(8).map(|a| Author(a.0.clone(), (a.1 / dice.roll(2, 4)).max(1), 0)).collect();
        top.sort_by_key(|a| -a.1);
        (&d.posts, top)
    } else {
        let posts = cx.db.all("SELECT author, text, url, captured_at, ai_category FROM posts WHERE source = 'group' AND source_id = ? ORDER BY captured_at DESC LIMIT 15", json!([id]))?;
        let top = cx.db.all("SELECT author, COUNT(*) n FROM posts WHERE source = 'group' AND source_id = ? AND author != '' AND captured_at >= ? GROUP BY author ORDER BY n DESC LIMIT 10", json!([id, d.days[0]]))?;
        (&posts.iter().map(|p| Post { author: s(&p["author"]), text: s(&p["text"]), url: s(&p["url"]), at: s(&p["captured_at"]), category: s(&p["ai_category"]) }).collect(), top.iter().map(|a| Author(s(&a["author"]), i(&a["n"]), 0)).collect())
    };
    let all: i64 = g.post_days.iter().sum();
    let tag = if g.privacy.is_empty() { String::new() } else { format!(r#"<span class="tag">{}</span>"#, h(&g.privacy)) };
    let mut out = format!(r#"<p><a href="{}">← All groups</a></p><div class="head"><h1>{}</h1>{tag}{}</div><div class="tiles">"#, back(cx, &d), h(&g.name), on_facebook(&g.url));
    out += &[tile("Members", &maybe(g.members), &(change(delta(&g.member_days, DAYS - 1)) + " in 30 days")),
        tile("Posts this week", &g.posts7.to_string(), &if g.before7 > 0 { change(Some(g.posts7 - g.before7)) + " vs last week" } else { "last 7 days".into() }),
        tile("Posts, 30 days", &all.to_string(), &format!("{} per day", one(all as f64 / DAYS as f64))),
        tile("Different posters", &g.authors.to_string(), "last 30 days"),
        tile("Leads found", &g.leads.to_string(), &format!("{} spam", g.spam))].concat();
    out += &format!(r#"</div><div class="grid2"><section class="card"><h2>Posts per day</h2>{}</section><section class="card"><h2>Members</h2>{}</section></div><div class="grid2">{}<section class="card"><h2>Latest posts</h2>"#, bars(&d.days, &g.post_days, "Posts per day"), line(&d.days, &g.member_days, "Members over time"), authors(&top, "Top posters, 30 days", false));
    if posts.is_empty() {
        out += r#"<div class="empty small">No posts captured yet.</div>"#;
    }
    for p in posts {
        let text = h(&narrow(&re!(r"[ \t\r\n\x0b\x0c]+").replace_all(&p.text, " "), 180));
        let category = if p.category.is_empty() { String::new() } else { format!(r#" · <span class="tag">{}</span>"#, h(&p.category)) };
        let text = if p.url.is_empty() { format!("<div>{text}</div>") } else { format!(r#"<a href="{}" target="_blank" rel="noopener">{text}</a>"#, h(&p.url)) };
        out += &format!(r#"<div class="lp"><div class="muted">{} · {}{category}</div>{text}</div>"#, if p.author.is_empty() { "Someone".into() } else { h(&p.author) }, ago(&p.at));
    }
    out += "</section></div>";
    layout(cx, &g.name, d.demo, &out)
}

#[cfg(test)]
#[test]
fn numbers() {
    let mut d = Dice::new(5489);
    assert_eq!(d.next(), 3_499_211_612); // the reference value of this generator
    assert_eq!((short(999), short(12_000), short(1_250_000)), ("999".into(), "12K".into(), "1.3M".into()));
    assert_eq!(delta(&vec![None, Some(5), None, Some(9)], 7), Some(4));
    assert_eq!(narrow("abcdef", 4), "abc…");
}
