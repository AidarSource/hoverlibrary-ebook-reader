use eframe::egui::*;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

static WORDS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("precache.json")).unwrap());

pub const OFFLINE: &str = "Connect to the internet to look up this word.";
pub static CACHE_PATH: OnceLock<PathBuf> = OnceLock::new();
type Reply = Arc<OnceLock<Arc<Value>>>;

struct Hit {
    word: String,
    expires: u64,
    data: Arc<Value>,
}

#[derive(Default)]
pub struct Cache {
    recent: Mutex<VecDeque<Hit>>,
}

impl Cache {
    pub fn lookup(
        &self,
        path: &Path,
        key: &str,
        fetch: impl Fn(bool) -> Result<String, String>,
    ) -> Arc<Value> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        {
            let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
            recent.retain(|h| h.expires > now);
            if let Some(i) = recent.iter().position(|h| h.word == key)
                && let Some(hit) = recent.remove(i)
            {
                let data = hit.data.clone();
                recent.push_back(hit);
                return data;
            }
        }
        let mut db = None;
        for _ in 0..2 {
            let opened = rusqlite::Connection::open(path).and_then(|db| {
                db.execute_batch(
                    "CREATE TABLE IF NOT EXISTS definitions(
                word TEXT PRIMARY KEY, data TEXT NOT NULL, expires INTEGER NOT NULL);
                CREATE INDEX IF NOT EXISTS expiry ON definitions(expires);
                DELETE FROM definitions WHERE expires <= unixepoch();",
                )?;
                Ok(db)
            });
            if let Err(e) = &opened
                && matches!(
                    e.sqlite_error_code(),
                    Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
                )
                && std::fs::remove_file(path).is_ok()
            {
                continue;
            }
            db = opened.ok();
            break;
        }
        let saved = db
            .as_ref()
            .and_then(|db| {
                db.query_row(
                    "SELECT data,expires FROM definitions WHERE word=?1 AND expires > unixepoch()",
                    [key],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?)),
                )
                .ok()
            })
            .and_then(|(text, expires)| Some((serde_json::from_str::<Value>(&text).ok()?, expires)))
            .filter(|(data, _)| {
                data["entries"][0]["definition"]
                    .as_str()
                    .is_some_and(|d| !d.is_empty())
            });
        let (data, expires) = if let Some(hit) = saved {
            hit
        } else {
            let data = Dictionary::lookup(key, fetch);
            if data["entries"][0]["definition"]
                .as_str()
                .is_none_or(str::is_empty)
            {
                return Arc::new(data);
            }
            let expires = db
                .as_ref()
                .and_then(|db| {
                    let tx = db.unchecked_transaction().ok()?;
                    let expires = tx
                        .query_row(
                            "INSERT OR REPLACE INTO definitions(word,data,expires)
                     VALUES(?1,?2,unixepoch('now','+10 months','floor')) RETURNING expires",
                            rusqlite::params![key, data.to_string()],
                            |row| row.get::<_, u64>(0),
                        )
                        .ok()?;
                    tx.execute(
                        "DELETE FROM definitions WHERE rowid IN (
                        SELECT rowid FROM definitions ORDER BY rowid DESC LIMIT -1 OFFSET 12000
                     )",
                        [],
                    )
                    .ok()?;
                    tx.commit().ok()?;
                    Some(expires)
                })
                .unwrap_or(now + 86400);
            (data, expires)
        };
        let data = Arc::new(data);
        let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        if recent.len() >= 300 {
            recent.pop_front();
        }
        recent.push_back(Hit {
            word: key.to_owned(),
            expires,
            data: data.clone(),
        });
        data
    }
}

#[derive(Default)]
pub struct Dictionary {
    pub enabled: bool,
    pub deadline: Option<Instant>,
    pub word: String,
    pub word_start: usize,
    pub anchor: Pos2,
    pub bounds: Option<(Pos2, Rect)>,
    pub position: Option<(Pos2, Rect)>,
    pub motion: Option<(f64, Pos2, Rect)>,
    pub card: Vec<Shape>,
    pub progress: f32,
    pub transition: Option<(bool, f64, f32)>,
    pub result: Option<Arc<Value>>,
    pub pending: Option<Reply>,
}

impl Dictionary {
    pub fn lookup(key: &str, fetch: impl Fn(bool) -> Result<String, String>) -> Value {
        if let Some(hit) = WORDS["words"].get(key) {
            return hit.clone();
        }
        static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^>]+>").unwrap());
        static START: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(?i)<div class="pr dictionary"[^>]*data-id="cacd"[^>]*>"#).unwrap()
        });
        static STOP: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(?i)<div class="pr dictionary"|<div[^>]*id="runtime_loader"|</body"#)
                .unwrap()
        });
        static ITEMS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(?is)<span class="pos dpos"[^>]*>(.*?)</span>|<div class="def ddef_d db"[^>]*>(.*?)</div>|<div class="examp dexamp"[^>]*>(.*?)</div>"#).unwrap()
        });
        let clean = |s: &str| {
            html_escape::decode_html_entities(&TAGS.replace_all(s, ""))
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut entries: Vec<Value> = vec![];
        let mut pos = String::new();
        let mut reason = "No American Dictionary entry".to_owned();
        match fetch(false) {
            Ok(html) => {
                if let Some(start) = START.find(&html) {
                    let tail = &html[start.end()..];
                    let block = &tail[..STOP.find(tail).map_or(tail.len(), |m| m.start())];
                    for m in ITEMS.captures_iter(block) {
                        if let Some(p) = m.get(1) {
                            pos = clean(p.as_str())
                        } else if let Some(d) = m.get(2) {
                            let text = clean(d.as_str());
                            let def = text.strip_suffix(':').unwrap_or(&text).trim();
                            if !def.is_empty() {
                                entries.push(
                                    json!({"partOfSpeech":pos,"definition":def,"example":""}),
                                );
                            }
                        } else if let Some(last) = entries.last_mut()
                            && last["example"] == ""
                        {
                            last["example"] = clean(&m[3]).into();
                        }
                        if entries.len() == 6 {
                            break;
                        }
                    }
                }
            }
            Err(e) => reason = e,
        }
        if !entries.is_empty() {
            return json!({"word":key,"entries":entries});
        }
        let backup = fetch(true);
        if reason == OFFLINE && !backup.as_ref().is_err_and(|e| e == OFFLINE) {
            reason = "Lookup failed".into();
        }
        if let Ok(body) = backup
            && let Ok(Value::Array(items)) = serde_json::from_str(&body)
        {
            'outer: for item in &items {
                for meaning in item["meanings"].as_array().into_iter().flatten() {
                    let pos = clean(meaning["partOfSpeech"].as_str().unwrap_or_default());
                    for d in meaning["definitions"].as_array().into_iter().flatten() {
                        let text = clean(d["definition"].as_str().unwrap_or_default());
                        let def = text.strip_suffix(':').unwrap_or(&text).trim();
                        if def.is_empty() {
                            continue;
                        }
                        entries.push(json!({"partOfSpeech":pos,"definition":def,"example":clean(d["example"].as_str().unwrap_or_default())}));
                        if entries.len() == 6 {
                            break 'outer;
                        }
                    }
                }
            }
            if !entries.is_empty() {
                return json!({"word":items[0]["word"].as_str().unwrap_or(key),"entries":entries,"source":"wiktionary"});
            }
        }
        json!({"reason":reason})
    }

    pub fn show(&mut self, ctx: &Context, screen: Rect, zoom: i32) {
        static CACHE: LazyLock<Cache> = LazyLock::new(Cache::default);
        static ACTIVE: Mutex<Vec<(String, Reply)>> = Mutex::new(Vec::new());
        if self.deadline.is_none()
            && self.result.is_none()
            && let Some(hit) = WORDS["words"].get(self.word.to_ascii_lowercase())
        {
            self.result = Some(Arc::new(hit.clone()));
        }
        if self.deadline.is_none() && self.result.is_none() {
            let key = self.word.to_ascii_lowercase();
            if let Some(reply) = &self.pending {
                self.result = reply.get().cloned();
            } else {
                let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((_, reply)) = active.iter().find(|(word, _)| word == &key) {
                    self.pending = Some(reply.clone());
                } else if active.len() < 4 {
                    let reply = Reply::default();
                    active.push((key.clone(), reply.clone()));
                    self.pending = Some(reply.clone());
                    let wake = ctx.clone();
                    let task = move || {
                        let fetch = |fallback| {
                            let (base, accept) = if fallback {
                                (
                                    "https://api.dictionaryapi.dev/api/v2/entries/en/",
                                    "application/json",
                                )
                            } else {
                                (
                                    "https://dictionary.cambridge.org/dictionary/english/",
                                    "text/html,application/xhtml+xml",
                                )
                            };
                            crate::CLIENT.get(format!("{base}{key}"))
                            .header("Accept", accept)
                            .header("Accept-Language", "en-US,en;q=0.9")
                            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36")
                            .config()
                            .timeout_resolve(Some(Duration::from_secs(4)))
                            .timeout_connect(Some(Duration::from_secs(4)))
                            .build()
                            .call()
                            .and_then(|mut res| {
                                res.body_mut().with_config().limit(4 * 1024 * 1024).read_to_string()
                            })
                            .map_err(|e| match e {
                                ureq::Error::StatusCode(404) => "Word not found".into(),
                                ureq::Error::StatusCode(n) => format!("HTTP {n}"),
                                ureq::Error::HostNotFound
                                | ureq::Error::ConnectionFailed
                                | ureq::Error::Io(_)
                                | ureq::Error::Timeout(_) => OFFLINE.into(),
                                _ => "Lookup failed".into(),
                            })
                        };
                        let data = match CACHE_PATH.get() {
                            Some(path) => CACHE.lookup(path, &key, fetch),
                            None => Arc::new(Self::lookup(&key, fetch)),
                        };
                        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
                        let _ = reply.set(data);
                        active.retain(|(word, _)| word != &key);
                        drop(active);
                        wake.request_repaint();
                    };
                    if std::thread::Builder::new().spawn(task).is_err() {
                        active.pop();
                        self.pending = None;
                        self.result = Some(Arc::new(json!({"reason":"Lookup failed"})));
                    }
                } else {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
            }
        }
        let data = self.result.as_deref().unwrap_or(&Value::Null);
        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("dictionary")));
        let ink = Color32::from_rgb(43, 38, 32);
        let muted = Color32::from_rgb(138, 122, 90);
        let scale = zoom as f32 / 100.;
        let width = (screen.width() - 16.).clamp(100., (420. * scale).max(380.));
        let inner = width - 42.;
        let families = ctx.fonts(|f| f.families());
        let font = |size, name: &str| {
            FontId::new(
                size,
                families
                    .iter()
                    .find(|f| matches!(f,FontFamily::Name(n) if n.as_ref()==name))
                    .cloned()
                    .unwrap_or_default(),
            )
        };
        let mut parts = vec![];
        let mut y = 19.;
        let mut w = width.min(260.);
        let text = |s: &str, name: &str, size: f32, color: Color32, max: f32| {
            let mut job =
                eframe::egui::text::LayoutJob::simple(s.into(), font(size, name), color, max);
            job.sections[0].format.line_height = Some(size * 1.6);
            job.sections[0].format.extra_letter_spacing = match name {
                "ArialBold" => size * 0.06,
                "GeorgiaBold" => -size * 0.005,
                _ => 0.,
            };
            painter.layout_job(job)
        };
        if let Some(reason) = data["reason"].as_str() {
            let g = text(reason, "ArialItalic", 15., muted, inner);
            w = w.max(g.size().x + 42.);
            y += g.size().y;
            parts.push(Shape::galley(pos2(21., 19.), g, muted));
        } else {
            let alt = data["source"] == "wiktionary";
            let loading = data.is_null();
            let tag = if loading {
                "loading…"
            } else if alt {
                "WIKTIONARY ✱"
            } else {
                "AMERICAN"
            };
            let color = if loading {
                muted
            } else if alt {
                Color32::from_rgb(31, 90, 138)
            } else {
                Color32::from_rgb(138, 90, 26)
            };
            let label = if loading {
                text(tag, "ArialItalic", 12., color, inner)
            } else {
                text(tag, "ArialBold", 11., color, inner)
            };
            let pad = if loading { 0. } else { 10. };
            let tw = label.size().x + 2. * pad;
            let title = text(
                data["word"].as_str().unwrap_or(&self.word),
                "GeorgiaBold",
                26.,
                ink,
                (inner - tw - 12.).max(1.),
            );
            let entries = data["entries"].as_array();
            w = if entries.is_some() {
                width
            } else {
                w.max(title.size().x + tw + 54.).min(width)
            };
            let x = w - 21. - tw;
            if !loading {
                parts.push(Shape::rect_filled(
                    Rect::from_min_size(pos2(x, y + 9.), vec2(tw, label.size().y + 8.)),
                    13,
                    if alt {
                        Color32::from_rgba_unmultiplied(40, 110, 192, 36)
                    } else {
                        Color32::from_rgba_unmultiplied(192, 130, 40, 36)
                    },
                ));
            }
            parts.push(Shape::galley(pos2(x + pad, y + 13.), label, color));
            parts.push(Shape::galley(pos2(21., y), title.clone(), ink));
            y += title.size().y + 10.;
            for m in entries.into_iter().flatten().take(2) {
                y += 12.;
                parts.push(Shape::line_segment(
                    [pos2(21., y), pos2(w - 21., y)],
                    Stroke::new(1f32, Color32::from_rgb(235, 226, 204)),
                ));
                y += 13.;
                if let Some(pos) = m["partOfSpeech"].as_str().filter(|s| !s.is_empty()) {
                    let g = text(pos, "ArialItalic", 13., muted, inner);
                    parts.push(Shape::galley(pos2(21., y), g.clone(), muted));
                    y += g.size().y + 4.;
                }
                let g = text(
                    m["definition"].as_str().unwrap_or_default(),
                    "Georgia",
                    19. * scale,
                    ink,
                    inner,
                );
                parts.push(Shape::galley(pos2(21., y), g.clone(), ink));
                y += g.size().y;
                if let Some(ex) = m["example"].as_str().filter(|s| !s.is_empty()) {
                    let c = Color32::from_rgb(92, 74, 42);
                    let g = text(
                        &format!("“{ex}”"),
                        "ArialItalic",
                        17. * scale,
                        c,
                        inner - 28.,
                    );
                    y += 10.;
                    parts.push(Shape::rect_filled(
                        Rect::from_min_size(pos2(21., y), vec2(inner, g.size().y + 20.)),
                        8,
                        Color32::from_rgb(242, 234, 215),
                    ));
                    parts.push(Shape::galley(pos2(35., y + 10.), g.clone(), c));
                    y += g.size().y + 20.;
                }
            }
        }
        let size = vec2(w, y + 15.);
        let mut origin = self.anchor + Vec2::splat(14.);
        for axis in 0..2 {
            if origin[axis] + size[axis] > screen.max[axis] - 8. {
                origin[axis] = (self.anchor[axis] - size[axis] - 14.).max(screen.min[axis] + 8.);
            }
        }
        self.bounds = Some((self.anchor, Rect::from_min_size(origin, size)));
        self.card.clear();
        for mut shape in parts {
            shape.translate(origin.to_vec2());
            self.card.push(shape);
        }
    }
}

#[test]
fn cache_restart_expiration_and_retry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dictionary.db");
    let cache = Cache::default();
    let key = "exampleword";
    let failed = cache.lookup(&path, key, |_| Err("Offline".into()));
    assert_eq!(failed["reason"], "Offline");
    assert!(cache.recent.lock().unwrap().is_empty());
    let db = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM definitions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    let data = cache.lookup(&path,key, |fallback|{
        assert!(!fallback);
        Ok(r#"<div class="pr dictionary" data-id="cacd"><div class="def ddef_d db">sample</div></div>"#.into())
    });
    assert_eq!(data["entries"][0]["definition"], "sample");
    drop(cache);
    let cache = Cache::default();
    assert_eq!(cache.lookup(&path, key, |_| panic!()), data);
    assert!(
        db.query_row(
            "SELECT abs(expires - unixepoch('now','+10 months','floor')) < 5 FROM definitions",
            [],
            |r| r.get::<_, bool>(0)
        )
        .unwrap()
    );
    db.execute("UPDATE definitions SET expires=unixepoch()", [])
        .unwrap();
    cache.recent.lock().unwrap()[0].expires = 0;
    let fresh = cache.lookup(&path, key, |fallback| {
        if fallback {
            Ok(
                r#"[{"word":"exampleword","meanings":[{"definitions":[{"definition":"fresh"}]}]}]"#
                    .into(),
            )
        } else {
            Err("Missing".into())
        }
    });
    assert_eq!(fresh["entries"][0]["definition"], "fresh");
    assert_eq!(Cache::default().lookup(&path, key, |_| panic!()), fresh);
}

#[test]
fn cache_capacity_and_recent_access() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dictionary.db");
    let cache = Cache::default();
    let fetch = |_| {
        Ok(r#"<div class="pr dictionary" data-id="cacd"><div class="def ddef_d db">sample</div></div>"#.to_string())
    };
    let data = cache.lookup(&path, "oldestword", fetch);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "WITH RECURSIVE words(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM words WHERE n<11999)
        INSERT INTO definitions SELECT 'test'||n,?1,unixepoch()+8000 FROM words",
        [data.to_string()],
    )
    .unwrap();
    for n in 1..300 {
        cache.lookup(&path, &format!("test{n}"), |_| panic!());
    }
    assert!(Arc::ptr_eq(
        &data,
        &cache.lookup(&path, "oldestword", |_| panic!())
    ));
    cache.lookup(&path, "newestword", fetch);
    let recent = cache.recent.lock().unwrap();
    assert_eq!(recent.len(), 300);
    assert_eq!(recent[0].word, "test2");
    assert_eq!(recent[298].word, "oldestword");
    assert_eq!(
        db.query_row(
            "SELECT count(*),sum(word='oldestword'),sum(word='newestword') FROM definitions",
            [],
            |r| Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?
            ))
        )
        .unwrap(),
        (12000, 0, 1)
    );
}

#[test]
fn hover_text_follows_reading_zoom_except_for_heading() {
    let ctx = Context::default();
    let mut dict = Dictionary {
        word: "world".into(),
        result: Some(Arc::new(
            json!({"entries":[{"definition":"planet","example":"Earth"}]}),
        )),
        ..Default::default()
    };
    let _ = ctx.run(Default::default(), |ctx| {
        for (zoom, definition, example) in [(75, 14.25, 12.75), (100, 19., 17.), (200, 38., 34.)] {
            dict.show(ctx, Rect::from_min_size(Pos2::ZERO, vec2(900., 800.)), zoom);
            let sizes: Vec<_> = dict
                .card
                .iter()
                .filter_map(|shape| match shape {
                    Shape::Text(t) => Some(t.galley.job.sections[0].format.font_id.size),
                    _ => None,
                })
                .collect();
            assert_eq!(sizes, [11., 26., definition, example]);
        }
    });
}

#[test]
fn damaged_cache_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dictionary.db");
    let fetch = |_| {
        Ok(r#"<div class="pr dictionary" data-id="cacd"><div class="def ddef_d db">sample</div></div>"#.to_string())
    };
    Cache::default().lookup(&path, "exampleword", fetch);
    let good = std::fs::read(&path).unwrap();
    for damaged in [vec![1; 5000], good[..good.len() / 2].to_vec()] {
        std::fs::write(&path, damaged).unwrap();
        let data = Cache::default().lookup(&path, "exampleword", fetch);
        assert_eq!(
            Cache::default().lookup(&path, "exampleword", |_| panic!()),
            data
        );
    }
}
