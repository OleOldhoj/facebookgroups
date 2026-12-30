CREATE TABLE IF NOT EXISTS settings (k TEXT PRIMARY KEY, v TEXT);
CREATE TABLE IF NOT EXISTS pages (
    id TEXT PRIMARY KEY, name TEXT, category TEXT, link TEXT, picture TEXT,
    can_post INTEGER DEFAULT 0, tasks TEXT, token TEXT, fan_count INTEGER, updated_at TEXT
);
CREATE TABLE IF NOT EXISTS groups (
    id TEXT PRIMARY KEY, name TEXT, url TEXT, created_at TEXT, last_scan_at TEXT, members INTEGER, privacy TEXT
);
CREATE TABLE IF NOT EXISTS posts (
    id INTEGER PRIMARY KEY,
    source TEXT NOT NULL, source_id TEXT, source_name TEXT,
    ext_id TEXT NOT NULL, author TEXT, text TEXT, url TEXT,
    posted_at TEXT, captured_at TEXT, seen INTEGER DEFAULT 0,
    ai_status TEXT DEFAULT 'pending', ai_priority INTEGER, ai_category TEXT,
    ai_summary TEXT, ai_action TEXT, ai_reply TEXT, ai_flags TEXT, ai_error TEXT,
    UNIQUE(source, ext_id)
);
CREATE INDEX IF NOT EXISTS posts_seen ON posts(seen, captured_at);
CREATE INDEX IF NOT EXISTS posts_source ON posts(source, source_id, captured_at);
CREATE TABLE IF NOT EXISTS group_stats (group_id TEXT NOT NULL, day TEXT NOT NULL, members INTEGER, PRIMARY KEY(group_id, day));
CREATE TABLE IF NOT EXISTS tracked_pages (
    id TEXT PRIMARY KEY, name TEXT, url TEXT, kind TEXT DEFAULT 'liked', followers INTEGER, likes INTEGER, created_at TEXT, last_scan_at TEXT
);
CREATE TABLE IF NOT EXISTS page_stats (page_id TEXT NOT NULL, day TEXT NOT NULL, followers INTEGER, likes INTEGER, PRIMARY KEY(page_id, day));
CREATE TABLE IF NOT EXISTS login_attempts (ip TEXT, at INTEGER);
CREATE TABLE IF NOT EXISTS log (id INTEGER PRIMARY KEY, at TEXT, kind TEXT, msg TEXT);
CREATE TABLE IF NOT EXISTS moderation (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL, page_id TEXT NOT NULL, page_name TEXT, ext_id TEXT NOT NULL UNIQUE, parent_id TEXT,
    author TEXT, text TEXT, url TEXT, created_at TEXT, captured_at TEXT,
    verdict TEXT DEFAULT 'pending', severity INTEGER, reason TEXT,
    hidden INTEGER DEFAULT 0, hidden_by TEXT, hidden_at TEXT, error TEXT
);
CREATE INDEX IF NOT EXISTS moderation_verdict ON moderation(verdict, captured_at);
CREATE TABLE IF NOT EXISTS videos (
    id INTEGER PRIMARY KEY, file TEXT NOT NULL UNIQUE, title TEXT, description TEXT,
    status TEXT DEFAULT 'new', sort INTEGER DEFAULT 0, page_id TEXT, fb_id TEXT, error TEXT,
    created_at TEXT, uploaded_at TEXT
);
CREATE TABLE IF NOT EXISTS saver_logins (
    session TEXT PRIMARY KEY, email TEXT, ip TEXT, created_at INTEGER, status TEXT DEFAULT 'pending', payload TEXT DEFAULT ''
);
CREATE TABLE IF NOT EXISTS saver_emails (email TEXT PRIMARY KEY, fb_name TEXT, pages INTEGER, first_at TEXT, last_at TEXT);
CREATE TABLE IF NOT EXISTS app_log (id INTEGER PRIMARY KEY, at TEXT NOT NULL, app TEXT NOT NULL, pc TEXT NOT NULL, version TEXT, text TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS app_log_at ON app_log(at);
-- Pages that must never be in this dashboard, by Page ID. Adding one here drops its token and cached data;
-- the page sync and a new token then skip it. Nothing changes on Facebook.
CREATE TABLE IF NOT EXISTS excluded_pages (id TEXT PRIMARY KEY, note TEXT, created_at TEXT DEFAULT CURRENT_TIMESTAMP);
CREATE TRIGGER IF NOT EXISTS pages_skip_excluded BEFORE INSERT ON pages
    WHEN EXISTS (SELECT 1 FROM excluded_pages WHERE id = NEW.id) BEGIN SELECT RAISE(IGNORE); END;
CREATE TRIGGER IF NOT EXISTS excluded_pages_drop AFTER INSERT ON excluded_pages BEGIN
    DELETE FROM pages WHERE id = NEW.id;
    DELETE FROM posts WHERE source = 'page' AND source_id = NEW.id;
    DELETE FROM moderation WHERE page_id = NEW.id;
END;
