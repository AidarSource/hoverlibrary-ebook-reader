use crate::{
    import::{ATTR, TOKENS},
    library::{Change, Library, Passage, TODAY},
};
use anyhow::{Result, ensure};
use eframe::egui::{text::LayoutJob, *};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

pub const THEMES: [(&str, [u8; 3], [u8; 3]); 4] = [
    ("Gray", [168, 173, 171], [38, 41, 43]),
    ("Paper", [241, 229, 205], [65, 52, 39]),
    ("Sage", [210, 223, 211], [38, 61, 52]),
    ("Dusk", [48, 54, 62], [226, 220, 208]),
];
#[derive(Clone, Copy, PartialEq)]
pub struct Appearance {
    pub paper: [u8; 3],
    pub ink: [u8; 3],
    pub zoom: i32,
    pub margins: [i32; 2],
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            paper: THEMES[0].1,
            ink: THEMES[0].2,
            zoom: 100,
            margins: [-1, -1],
        }
    }
}
impl Appearance {
    pub fn new(lib: &Library) -> Self {
        let mut a = Self::default();
        let db = &lib.db;
        for (key, rgb) in [("paper", &mut a.paper), ("ink", &mut a.ink)] {
            if let Ok(value) = db.query_row("SELECT value FROM state WHERE key=?", [key], |r| {
                r.get::<_, String>(0)
            }) && value.len() == 7
                && value.starts_with('#')
                && let Ok(n) = u32::from_str_radix(&value[1..], 16)
            {
                *rgb = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
            }
        }
        for (key, n) in [("zoom", &mut a.zoom), ("left_margin", &mut a.margins[0])] {
            if let Ok(x) = db.query_row("SELECT value FROM state WHERE key=?", [key], |r| {
                r.get::<_, i32>(0)
            }) && (if key == "zoom" {
                (75..=200).contains(&x) && x % 5 == 0
            } else {
                (2..=40).contains(&x)
            }) {
                *n = x;
            }
        }
        if let Ok(x) = db.query_row(
            "SELECT value FROM state WHERE key='right_margin'",
            [],
            |r| r.get::<_, i32>(0),
        ) && (2..=40).contains(&x)
        {
            a.margins[1] = x;
        }
        a
    }
    pub fn apply(&self, lib: &mut Library) -> Result<()> {
        let tx = lib.db.transaction()?;
        for (key, [r, g, b]) in [("paper", self.paper), ("ink", self.ink)] {
            tx.execute(
                "REPLACE INTO state VALUES(?,?)",
                [key, &format!("#{r:02x}{g:02x}{b:02x}")],
            )?;
        }
        for (key, x) in [
            ("zoom", self.zoom),
            ("left_margin", self.margins[0]),
            ("right_margin", self.margins[1]),
        ] {
            tx.execute("REPLACE INTO state VALUES(?,?)", rusqlite::params![key, x])?;
        }
        tx.commit()?;
        Ok(())
    }
}

struct Block {
    pos: Pos2,
    job: Arc<LayoutJob>,
    extent: Vec2,
    shift: f32,
    start: usize,
    pictures: Vec<(String, Rect)>,
    size: Vec2,
}
struct Line {
    top: f32,
    bottom: f32,
    anchor: usize,
    block: usize,
    start: usize,
}
#[derive(Default)]
pub struct Page {
    blocks: Vec<Block>,
    lines: Vec<Line>,
    chars: Vec<char>,
    raised: Vec<usize>,
    cells: Vec<Rect>,
    limit: f32,
    size: Vec2,
    scale: f32,
    appearance: Appearance,
}
impl Page {
    fn new(
        ctx: &Context,
        src: &str,
        size: Vec2,
        a: Appearance,
        [left, right]: [f32; 2],
    ) -> Result<Self> {
        let mut page = Self {
            size,
            scale: ctx.pixels_per_point(),
            appearance: a,
            ..Self::default()
        };
        let z = a.zoom as f32 / 100.;

        let width = (size.x - left - right).max(64.);
        let mut y = 72f32;
        let mut utf = 0;
        let mut job = LayoutJob::default();
        let mut kind = String::new();
        let mut flags = [false; 7];
        let mut picture = String::new();
        let mut inline: Vec<(String, usize, Vec2)> = Vec::new();
        let mut image_size = Vec2::ZERO;
        let mut in_p = false;
        let mut cols = 0;
        let mut col = 0;
        let mut row_top = 0.;
        let mut row_bottom = 0.;
        let mut cell_w = 0.;
        let mut cell_x = left;
        let mut col_w = width;
        let mut table_lines = 0;
        for token in TOKENS.find_iter(src) {
            let t = token.as_str();
            if t.starts_with("<table") {
                let html = src[token.end()..].split("</table>").next().unwrap_or("");
                cols = html
                    .split("</tr>")
                    .map(|s| s.matches("<td").count())
                    .max()
                    .unwrap_or(1)
                    .clamp(1, 20);
                cell_w = width / cols as f32;
                y += 12.;
                utf += 1;
            } else if t == "<tr>" {
                col = 0;
                row_top = y;
                row_bottom = y;
                table_lines = page.lines.len();
            } else if t.starts_with("<td") {
                y = row_top + 10.;
                cell_x = left + cell_w * col as f32 + 9.;
                col_w = (cell_w - 18.).max(20.);
                col += 1;
            } else if t == "</td>" {
                row_bottom = f32::max(row_bottom, y + 10.);
            } else if t == "</tr>" {
                y = row_bottom;
                for n in 0..cols {
                    page.cells.push(Rect::from_min_size(
                        pos2(left + n as f32 * cell_w, row_top),
                        vec2(cell_w, y - row_top),
                    ));
                }
                page.lines[table_lines..].sort_by(|a, b| a.top.total_cmp(&b.top));
            } else if t == "</table>" {
                col_w = width;
                cell_x = left;
                y += 27.;
                utf += 1;
            } else if t.starts_with("<p>") || t.starts_with("<p ") {
                in_p = true;
                job = LayoutJob::default();
                flags.fill(false);
                picture.clear();
                inline.clear();
                image_size = Vec2::ZERO;
                kind = ATTR
                    .captures_iter(t)
                    .find(|c| &c[1] == "class")
                    .map(|c| c.get(2).or(c.get(3)).unwrap().as_str().to_owned())
                    .unwrap_or_default();
            } else if t == "</p>" && in_p {
                in_p = false;
                let mut x = cell_x;
                let mut available = col_w;
                let mut after = 15.;
                let mut before = 0.;
                match kind.as_str() {
                    "h1" => {
                        before = 72.;
                        after = 40.;
                    }
                    "h2" => {
                        before = 64.;
                        after = 32.;
                    }
                    "h3" => {
                        before = 44.;
                        after = 22.;
                    }
                    "h4" => before = 30.,
                    "gap" | "cell" => after = 0.,
                    "quote" => {
                        x += 38.;
                        available -= 76.;
                    }
                    "verse" => {
                        x += 77.;
                        available -= 77.;
                    }
                    "epigraph" => {
                        let inset = (available * 0.35).min(192.);
                        x += inset;
                        available -= inset;
                    }
                    s if s.starts_with("item") || s.starts_with("more") => {
                        let d = if s.ends_with('3') {
                            100.
                        } else if s.ends_with('2') {
                            62.
                        } else {
                            24.
                        };
                        x += d;
                        available -= d;
                    }
                    _ => {}
                }
                if !page.blocks.is_empty() {
                    y += before;
                }
                y = (y * page.scale).round() / page.scale;
                job.wrap.max_width = available.max(20.).round();
                job.halign = match kind.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "center" => Align::Center,
                    "right" => Align::RIGHT,
                    _ => Align::LEFT,
                };
                let galley = ctx.fonts(|f| {
                    epaint::text::layout(&mut f.lock().fonts, Arc::new(std::mem::take(&mut job)))
                });
                let shift = -galley.rect.min.x;
                let start = page.chars.len();
                let n = page.blocks.len();
                let text = galley.text();
                let mut chars = text.chars();
                let mut pictures = vec![];
                if !picture.is_empty() && text.trim().is_empty() {
                    let factor = (available.max(10.) / image_size.x)
                        .min((size.y - 88.).clamp(40., 800.) / image_size.y)
                        .min(1.);
                    image_size *= factor;
                    x += (available - image_size.x) / 2.;
                    pictures.push((
                        std::mem::take(&mut picture),
                        Rect::from_min_size(Pos2::ZERO, image_size),
                    ));
                    page.lines.push(Line {
                        top: y,
                        bottom: y + image_size.y,
                        anchor: utf,
                        block: n,
                        start,
                    });
                    page.chars.push('\u{fffc}');
                    utf += 1;
                } else {
                    if matches!(kind.as_str(), "h1" | "h2" | "h3" | "h4" | "center") {
                        x += (available - galley.size().x) / 2.;
                    }
                    if kind == "right" {
                        x += available - galley.size().x;
                    }
                    let mut glyph = 0;
                    for r in &galley.rows {
                        let from = start + glyph;
                        for (name, at, sz) in &inline {
                            if (glyph..glyph + r.glyphs.len()).contains(at) {
                                let left = shift + r.x_offset(*at - glyph);
                                let point = r.pos + vec2(left, (r.size.y - sz.y) / 2.);
                                pictures.push((name.clone(), Rect::from_min_size(point, *sz)));
                            }
                        }
                        let fillers = inline
                            .iter()
                            .filter(|(_, at, _)| {
                                (glyph..glyph + r.glyphs.len()).contains(&(at + 1))
                            })
                            .count();
                        glyph += r.glyphs.len() + usize::from(r.ends_with_newline);
                        page.lines.push(Line {
                            top: y + r.pos.y,
                            bottom: y + r.pos.y + r.size.y,
                            anchor: utf,
                            block: n,
                            start: from,
                        });
                        for c in chars
                            .by_ref()
                            .take(r.glyphs.len() + usize::from(r.ends_with_newline))
                        {
                            utf += c.len_utf16();
                        }
                        utf -= fillers;
                    }
                    page.chars.extend(text.chars());
                }
                page.chars.push('\n');
                utf += 1;
                let pos = pos2(x, y);
                y += galley.size().y.max(image_size.y) + after;
                page.blocks.push(Block {
                    pos,
                    extent: galley.size(),
                    shift,
                    job: galley.job,
                    start,
                    pictures,
                    size: image_size,
                });
            } else if in_p {
                if t.starts_with("<img") {
                    let mut dims = [1., 1.];
                    for c in ATTR.captures_iter(t) {
                        let val = c.get(2).or(c.get(3)).unwrap().as_str();
                        match &c[1] {
                            "src" => picture = val.to_owned(),
                            "width" => {
                                dims[0] = val.parse::<u32>().unwrap_or(1).clamp(1, 65536) as f32
                            }
                            "height" => {
                                dims[1] = val.parse::<u32>().unwrap_or(1).clamp(1, 65536) as f32
                            }
                            _ => {}
                        }
                    }
                    image_size = vec2(dims[0], dims[1]);
                    if kind != "picture"
                        && (!job.text.is_empty()
                            || !src[token.end()..].trim_start().starts_with("</p>"))
                    {
                        let factor = (col_w / image_size.x).min(40. * z / image_size.y).min(1.);
                        let sz = image_size * factor;
                        inline.push((std::mem::take(&mut picture), job.text.chars().count(), sz));
                        job.append(
                            "\u{fffc}\u{2060}",
                            0.,
                            TextFormat {
                                font_id: FontId::proportional(1.),
                                color: Color32::TRANSPARENT,
                                extra_letter_spacing: sz.x,
                                line_height: Some(sz.y.max(38.4 * z)),
                                ..Default::default()
                            },
                        );
                        image_size = Vec2::ZERO;
                    }
                    continue;
                }
                if t.starts_with('<') && !t.starts_with("<br") {
                    let name = t.trim_matches(['<', '/', '>']);
                    if let Some(i) = ["b", "i", "s", "u", "code", "sup", "sub"]
                        .iter()
                        .position(|s| *s == name)
                    {
                        flags[i] = !t.starts_with("</");
                    }
                    continue;
                }
                let words = if t.starts_with("<br") {
                    "\n".into()
                } else {
                    html_escape::decode_html_entities(t)
                        .chars()
                        .map(|c| match c {
                            '\u{ad}' | '\u{fe0e}' | '\u{fe0f}' => '\u{2060}',
                            '\u{2010}' | '\u{2011}' => '-',
                            '\u{2012}' => '–',
                            '\u{2028}' | '\u{2029}' => '\n',
                            '\u{80}'..='\u{9f}' => encoding_rs::WINDOWS_1252
                                .decode_without_bom_handling(&[c as u8])
                                .0
                                .chars()
                                .next()
                                .unwrap_or(c),
                            _ => c,
                        })
                        .collect::<String>()
                };
                let heading = matches!(kind.as_str(), "h1" | "h2" | "h3" | "h4");
                let (mut font, lh) = match kind.as_str() {
                    "h1" => (36., 50.),
                    "h2" => (30., 44.),
                    "h3" => (26., 40.),
                    "cell" => (20., 32.),
                    _ => (24., 38.4),
                };
                if flags[4] {
                    font = 21.;
                }
                if flags[5] || flags[6] {
                    font *= 0.7;
                }
                let family = if flags[4] {
                    FontFamily::Monospace
                } else {
                    FontFamily::Name(
                        match (heading || flags[0], flags[1] || kind == "epigraph") {
                            (true, true) => "BoldItalic",
                            (true, false) => "Bold",
                            (false, true) => "Italic",
                            _ => "Regular",
                        }
                        .into(),
                    )
                };
                let indent = if job.text.is_empty() && kind.is_empty() {
                    38.4
                } else {
                    0.
                };
                let stroke = Stroke::new(1f32, Color32::from_rgb(a.ink[0], a.ink[1], a.ink[2]));
                if flags[5] || flags[6] {
                    let first = page.chars.len() + job.text.chars().count();
                    page.raised.extend(first..first + words.chars().count());
                }
                job.append(
                    &words,
                    indent,
                    TextFormat {
                        font_id: FontId::new((font * z).round().max(17.), family),
                        line_height: Some(lh * z),
                        valign: if flags[5] {
                            Align::TOP
                        } else if flags[6] {
                            Align::BOTTOM
                        } else {
                            Align::Center
                        },
                        color: stroke.color,
                        underline: if flags[3] { stroke } else { Stroke::NONE },
                        strikethrough: if flags[2] { stroke } else { Stroke::NONE },
                        ..Default::default()
                    },
                );
            }
        }
        ensure!(
            !page.lines.is_empty(),
            "No readable paragraphs in this book."
        );
        page.limit = (y + 120. - size.y).max(0.);
        Ok(page)
    }
}
pub struct Reader {
    pub dictionary: crate::dictionary::Dictionary,
    pub id: i64,
    pub title: String,
    pub src: String,
    pub page_is_new: bool,
    page: Page,
    anchor: usize,
    shift: f32,
    offset: f64,
    goal: f32,
    lead: f64,
    trail: f64,
    pull: f32,
    most: f32,
    ghost: f32,
    instant: Instant,
    pace: bool,
    march: i32,
    pressed: Instant,
    adrift: bool,
    meter: f32,
    rail: f32,
    tracked: Option<Instant>,
    seeking: bool,
    grip: Option<f32>,
    thumb: Rect,
    selecting: bool,
    selection: [usize; 2],
    struck: Option<(f64, Pos2)>,
    whole: Option<[usize; 3]>,
    copied: Option<Instant>,
    zoom_delta: f32,
    pub ink: [u8; 3],
    pub images: HashMap<String, TextureHandle>,
    dirty: Option<Instant>,
    retry: Option<Instant>,
    pub panel: bool,
    pub colors: u8,
    pub opened: Instant,
    pub greeting: bool,
    pub drift: Option<(LayerId, usize, usize, f32)>,
    pub bar: Option<Rect>,
    pub think: Option<usize>,
    pub fault: Option<String>,
    pub noted: Option<usize>,
    pub spot: Option<Rect>,
    visit: Option<usize>,
    landing: f32,
    origin: Option<(usize, f32, f64)>,
    home: f32,
    joined: bool,
    pill: Rect,
    offer: bool,
    point: f32,
    pub shut: Option<(Rect, Instant)>,
    marks: Vec<(usize, Rect)>,
    tapped: Option<usize>,
    ranges: Option<Vec<[usize; 2]>>,
    glow: Vec<([usize; 2], f32)>,
    glowed: Option<Instant>,
    aim: Option<usize>,
    ribbon: Option<Option<usize>>,
    pub laid: Option<Instant>,
    pub loose: Option<(usize, Instant, f32)>,
    #[cfg(feature = "isolated")]
    pub probe: Option<f32>,
}
impl Reader {
    pub fn new(lib: &Library, id: i64, visit: Option<usize>) -> Result<Self> {
        let (title, src, anchor, shift, progress) = lib.db.query_row(
            "SELECT title,content,anchor,shift,progress FROM books WHERE id=?",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get::<_, Option<f64>>(4)?,
                ))
            },
        )?;
        let greeting = lib.books.iter().any(|b| b.id == id && b.progress.is_none());
        Ok(Self {
            id,
            title,
            src,
            dictionary: crate::dictionary::Dictionary {
                enabled: lib.db.query_row(
                    "SELECT COALESCE((SELECT value FROM state WHERE key='hover_lookup'),1)",
                    [],
                    |r| r.get::<_, i32>(0),
                )? != 0,
                ..Default::default()
            },
            page_is_new: true,
            page: Page::default(),
            anchor,
            shift,
            offset: 0.,
            goal: 0.,
            lead: 0.,
            trail: 0.,
            pull: 14.,
            most: 38.4 * 30.,
            ghost: 0.,
            instant: Instant::now(),
            pace: false,
            march: 0,
            pressed: Instant::now(),
            adrift: false,
            meter: 0.,
            rail: 0.,
            tracked: None,
            seeking: false,
            grip: None,
            thumb: Rect::NOTHING,
            selecting: false,
            selection: [0; 2],
            struck: None,
            whole: None,
            copied: None,
            zoom_delta: 0.,
            ink: THEMES[0].2,
            images: HashMap::new(),
            dirty: None,
            retry: None,
            panel: false,
            colors: 0,
            opened: Instant::now(),
            greeting,
            drift: None,
            bar: None,
            think: None,
            fault: None,
            noted: None,
            spot: None,
            visit,
            landing: 0.,
            origin: visit.and(progress).map(|p| (anchor, shift, p)),
            home: 0.,
            joined: visit.is_none(),
            pill: Rect::NOTHING,
            offer: false,
            point: 0.,
            shut: None,
            marks: vec![],
            tapped: None,
            ranges: None,
            glow: vec![],
            glowed: None,
            aim: None,
            ribbon: None,
            laid: None,
            loose: None,
            #[cfg(feature = "isolated")]
            probe: None,
        })
    }
    pub fn open(lib: &mut Library, id: i64) -> Result<Self> {
        let reader = Self::new(lib, id, None)?;
        lib.update(id, Change::Open)?;
        Ok(reader)
    }
    pub fn save(&mut self, lib: &mut Library) -> Result<()> {
        if self.dirty.is_none() {
            return Ok(());
        }
        let tall = self.page.size.y;
        let ahead = self.landing - self.home;
        let near = (-tall * 3.0..=tall).contains(&ahead);
        let passed = near && self.goal > self.home + ahead.max(0.) + tall / 2.;
        let back = (self.goal - self.home).abs() < 1.;
        let far = (self.goal - self.landing).abs() > tall * 3.;
        let lines = &self.page.lines;
        let k = lines
            .partition_point(|l| l.top < self.goal - 0.5)
            .min(lines.len() - 1);
        let row = &lines[k];
        self.anchor = row.anchor;
        self.shift = self.goal - row.top;
        let progress = if self.page.limit > 0. {
            self.goal / self.page.limit
        } else {
            1.
        };
        if !self.joined && (self.origin.is_none() || passed || back || far) {
            lib.update(self.id, Change::Open)?;
            self.joined = true;
        }
        if self.joined {
            lib.update(
                self.id,
                Change::Position(self.anchor, self.shift, progress.into()),
            )?;
        }
        if passed || back {
            self.origin = None;
        }
        self.dirty = None;
        self.retry = None;
        Ok(())
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        lib: &mut Library,
        a: &mut Appearance,
        active: bool,
        animate: bool,
        covered: bool,
    ) -> Result<()> {
        let ctx = ui.ctx().clone();
        let screen = ui.max_rect();
        let height = screen.height();
        let width = screen.width();
        let [left, right] = a.margins.map(|n| {
            if n < 0 {
                32f32.max((width - 960.) / 2.)
            } else {
                (width * n as f32 / 100.)
                    .round()
                    .clamp(20., ((width - 360.) / 2.).max(20.))
            }
        });
        let footer: f32 = if left >= 104. { 8. } else { 56. };
        let seek_top = screen.bottom() - footer.min(20.);
        let size = vec2(width, (height - footer).max(100.));
        let rect = Rect::from_min_size(screen.min, size);
        let now = Instant::now();
        let ratio = ctx.pixels_per_point();
        let events = if active {
            ctx.input(|i| i.events.clone())
        } else {
            vec![]
        };
        let previous = self.offset;
        if active && events.iter().any(|e| {
            matches!(e, Event::Key { key: Key::X, pressed: true, repeat: false, modifiers, .. } if modifiers.alt)
        }) {
            self.dictionary.enabled = !self.dictionary.enabled;
            lib.db.execute(
                "REPLACE INTO state VALUES('hover_lookup',?)",
                [i32::from(self.dictionary.enabled)],
            )?;
        }
        let mut steps = 0;
        let mut zoom_reset = false;
        for event in &events {
            match event {
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                } if modifiers.ctrl || modifiers.command => {
                    self.zoom_delta += match unit {
                        MouseWheelUnit::Line => delta.y * 120.,
                        MouseWheelUnit::Point => delta.y * 120. / 38.4,
                        MouseWheelUnit::Page => delta.y * 360.,
                    };
                    let n = (self.zoom_delta / 120.).trunc();
                    self.zoom_delta -= n * 120.;
                    steps += n as i32;
                }
                Event::MouseWheel { .. } => self.zoom_delta = 0.,
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !modifiers.alt => match key {
                    Key::Num0 if modifiers.ctrl || modifiers.command => zoom_reset = true,
                    Key::Plus => steps += 1,
                    Key::Equals if modifiers.ctrl || modifiers.command || modifiers.shift => {
                        steps += 1
                    }
                    Key::Minus => steps -= 1,
                    _ => {}
                },
                _ => {}
            }
        }
        if ctx.input(|i| !i.modifiers.ctrl && !i.modifiers.command)
            && !events
                .iter()
                .any(|e| matches!(e, Event::MouseWheel { modifiers, .. } if modifiers.ctrl || modifiers.command))
        {
            self.zoom_delta = 0.;
        }
        if zoom_reset {
            a.zoom = 100;
        } else {
            a.zoom = (a.zoom + 5 * steps.clamp(-40, 40)).clamp(75, 200);
        }
        if self.page.size != size || self.page.scale != ratio || self.page.appearance != *a {
            self.march = 0;
            self.adrift = false;
            self.pace = false;
            self.ghost = 0.;
            let _ = self.save(lib);
            self.dictionary.deadline = None;
            self.dictionary.word.clear();
            self.dictionary.pending = None;
            self.dictionary.result = None;
            self.offer = false;
            self.page = Page::new(&ctx, &self.src, size, *a, [left, right])?;
            let lines = &self.page.lines;
            if let Some(start) = self.visit {
                let line = lines
                    .iter()
                    .filter(|l| l.start <= start)
                    .max_by_key(|l| l.start)
                    .unwrap_or(&lines[0]);
                let goal = line.top - size.y * 0.3;
                let k = lines.partition_point(|l| l.bottom <= goal);
                let snap = lines[k.min(lines.len() - 1)].top - 5.;
                self.landing = if goal < lines[0].top - 5. {
                    0.
                } else if goal - snap < line.bottom - line.top {
                    snap
                } else {
                    goal
                }
                .clamp(0., self.page.limit);
                if self.page_is_new {
                    let k = lines
                        .partition_point(|l| l.top < self.landing - 0.5)
                        .min(lines.len() - 1);
                    self.anchor = lines[k].anchor;
                    self.shift = self.landing - lines[k].top;
                }
            }
            let place = |anchor: usize, shift: f32| {
                let line = lines
                    .iter()
                    .filter(|l| l.anchor <= anchor)
                    .max_by_key(|l| l.anchor)
                    .unwrap_or(&lines[0]);
                (line.top + shift.min(line.bottom - line.top)).clamp(0., self.page.limit)
            };
            self.goal = place(self.anchor, self.shift);
            self.home = self.origin.map_or(0., |o| place(o.0, o.1));
            self.page_is_new = false;
            self.offset = self.goal.into();
            self.lead = self.offset;
            self.trail = self.offset;
        }
        let page = &self.page;
        let lines = &page.lines;
        let count = lines.len();
        let limit = page.limit;
        let lh = 38.4 * a.zoom as f32 / 100.;
        let before = self.goal;
        let moved = self.offset;
        let edge = |y: f32| lines[lines.partition_point(|l| l.bottom <= y).min(count - 1)].top - 5.;
        let drawn = |top: f32| {
            let fold = top + size.y;
            let cut = &lines[lines.partition_point(|l| l.bottom <= fold).min(count - 1)];
            if cut.top - 1. < fold
                && fold < cut.bottom - 1.5
                && (cut.bottom - cut.top < size.y / 3. || fold - cut.top < lh * 2.)
            {
                cut.top - 1. - top
            } else {
                size.y
            }
        };
        let sight = |top: f32| {
            let foot = top + drawn(top);
            let first = lines.partition_point(|l| l.bottom <= top + 6.);
            let first = first.min(count - 1);
            let last = lines.partition_point(|l| l.top < foot - 1.);
            first..last.max(first + 1)
        };
        let letters = |b: usize| {
            let end = page.blocks.get(b + 1).map_or(page.chars.len(), |n| n.start);
            page.chars[page.blocks[b].start..end]
                .iter()
                .any(|c| c.is_alphanumeric())
        };
        let blank = |b: usize| {
            let end = page.blocks.get(b + 1).map_or(page.chars.len(), |n| n.start);
            page.chars[page.blocks[b].start..end]
                .iter()
                .all(|c| c.is_whitespace())
        };
        #[cfg(windows)]
        let wheel_lines = {
            let mut lines = 3u32;
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
                    0x68,
                    0,
                    std::ptr::addr_of_mut!(lines).cast(),
                    0,
                );
            }
            lines
        };
        #[cfg(unix)]
        let wheel_lines = 3u32;
        let mut keep = None;
        let mut lay = false;
        let mut leap = false;
        for event in &events {
            match event {
                Event::Key {
                    key: Key::Escape,
                    pressed: true,
                    ..
                } if self.offer => {
                    self.offer = false;
                    self.selection = [0; 2];
                }
                Event::Key {
                    key: key @ (Key::H | Key::N),
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if !modifiers.any() && !self.panel => keep = Some(*key == Key::N),
                Event::Key {
                    key: Key::S,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if !modifiers.any() && !self.panel => lay = true,
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                } if !modifiers.ctrl && !modifiers.command && !self.panel && delta.y != 0. => {
                    let n = wheel_lines as f32;
                    let reach = (lh
                        * if wheel_lines > 0 && wheel_lines < 20 {
                            n
                        } else {
                            20.
                        })
                    .min(size.y - lh);
                    let turn = match unit {
                        MouseWheelUnit::Line => delta.y * 120.,
                        MouseWheelUnit::Point => delta.y * 120. / reach.max(1.),
                        MouseWheelUnit::Page => delta.y * 120. * size.y / reach.max(1.),
                    };
                    let ahead = (self.offset as f32 - self.goal) * turn.signum();
                    let rushed = self.pace
                        && ahead > 0.
                        && (self.most > 38.4 * 100. || ahead > size.y * 0.75);
                    let mut goal;
                    if turn.abs() < 120. || *unit == MouseWheelUnit::Point {
                        self.pull = 70.;
                        self.most = f32::INFINITY;
                        goal = self.goal - turn / 120. * reach;
                    } else {
                        self.pull = 14.;
                        self.most = if rushed {
                            (38.4f32 * 150.).max(ahead * 8.)
                        } else {
                            38.4 * 30.
                        };
                        goal = self.goal
                            - turn / 120.
                                * if rushed || !(wheel_lines > 0 && wheel_lines < 20) {
                                    reach
                                } else {
                                    reach.min((lh * 3.).max(reach / 2.))
                                };
                        let snap = edge(goal + lh / 2.);
                        if (snap - goal).abs() < lh - 1. {
                            goal = snap;
                        }
                    }
                    self.goal = goal.clamp(0., limit);
                    if !self.pace {
                        self.lead = self.offset;
                        self.trail = self.offset;
                        self.instant = now;
                        self.pace = true;
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } if !modifiers.alt && !modifiers.ctrl && !modifiers.command => {
                    let step = match key {
                        Key::ArrowDown => 1,
                        Key::ArrowUp => -1,
                        _ => 0,
                    };
                    let back = matches!(key, Key::PageUp | Key::ArrowLeft)
                        || *key == Key::Space && modifiers.shift;
                    let ahead =
                        matches!(key, Key::PageDown | Key::ArrowRight | Key::Space) && !back;
                    if *repeat
                        && (step != 0
                            || (ahead || back)
                                && (self.goal - self.offset as f32).abs() > height / 4.)
                    {
                        continue;
                    }
                    let top = self.goal;
                    let fold = top + size.y;
                    let j = lines.partition_point(|l| l.bottom <= fold).min(count - 1);
                    let following = if top + 6. < lines[j].top
                        && lines[j].top < fold + 5.
                        && lines[j].bottom > fold + 1.5
                    {
                        lines[j].top - 5.
                    } else {
                        fold
                    };
                    let first = lines.partition_point(|l| l.bottom <= top).min(count - 1);
                    let preceding = if lines[first].top < top - 1.
                        && lines[first].bottom - lines[first].top < size.y / 3.
                    {
                        lines[first].bottom
                    } else {
                        top
                    };
                    let mut goal = match key {
                        Key::Home => 0.,
                        Key::End => limit,
                        _ if step != 0 => {
                            self.march = step;
                            self.pressed = now;
                            self.goal + lh * step as f32
                        }
                        Key::PageDown => {
                            let mut k = lines
                                .partition_point(|l| l.bottom <= following)
                                .min(count - 1);
                            while (lines[k].top < following + 4. || blank(lines[k].block))
                                && k + 1 < count
                            {
                                k += 1;
                            }
                            let least = lines[k].bottom - size.y;
                            let mut edge = following;
                            let mut block = Some(lines[k].block);
                            while let Some(b) = block
                                && edge > following - size.y / 2.
                            {
                                edge = page.blocks[b].pos.y - 5.;
                                if edge < following - 1. && letters(b) {
                                    break;
                                }
                                block = b.checked_sub(1);
                            }
                            (if edge > following - size.y / 2. {
                                edge
                            } else {
                                following - size.y / 4.
                            })
                            .max(least)
                            .min(following)
                        }
                        Key::PageUp => {
                            let mut k = first;
                            let mut most = lines[k].top - 5.;
                            while (most > self.goal - 1. || blank(lines[k].block)) && k > 0 {
                                k -= 1;
                                most = lines[k].top - 5.;
                            }
                            let mut edge = self.goal;
                            let mut b = lines[first].block;
                            while b < page.blocks.len() && edge < self.goal + size.y / 2. {
                                let block = &page.blocks[b];
                                edge = block.pos.y + block.extent.y.max(block.size.y);
                                if edge > self.goal + 1. && letters(b) {
                                    break;
                                }
                                b += 1;
                            }
                            ((if edge < self.goal + size.y / 2. {
                                edge
                            } else {
                                self.goal + size.y / 4.
                            }) - size.y)
                                .min(most)
                        }
                        _ if ahead => following,
                        _ if back => preceding - size.y,
                        _ => continue,
                    };
                    let turned = back || *key == Key::PageDown;
                    if 0. < goal && goal < limit && (turned || !ahead) {
                        let probe = if turned { goal } else { goal + lh / 2. };
                        let mut k = lines.partition_point(|l| l.bottom <= probe).min(count - 1);
                        let mut snap = lines[k].top - 5.;
                        while turned && snap < goal - 1. && k + 1 < count {
                            k += 1;
                            snap = lines[k].top - 5.;
                        }
                        if turned
                            && goal - 1. <= snap
                            && snap < (if back { self.goal } else { following }) - 1.
                            || !turned && (snap - goal).abs() < lh - 1.
                        {
                            goal = snap;
                        } else if ahead {
                            goal = following;
                        }
                    }
                    let goal = goal.clamp(0., limit);
                    if matches!(key, Key::Home | Key::End) {
                        leap = true;
                        self.offset = self
                            .offset
                            .clamp((goal - height * 2.).into(), (goal + height * 2.).into());
                        self.lead = self.offset;
                        self.trail = self.offset;
                    }
                    self.goal = goal;
                    self.pull = if step != 0 { 16. } else { 11. };
                    self.most = if step != 0 {
                        38.4 * 30.
                    } else if (goal - self.offset as f32).abs() < height * 1.5 {
                        38.4 * 60.
                    } else {
                        f32::INFINITY
                    };
                    if !self.pace {
                        self.lead = self.offset;
                        self.trail = self.offset;
                        self.instant = now;
                        self.pace = true;
                    }
                }
                Event::Key {
                    key,
                    pressed: false,
                    ..
                } if matches!(key, Key::ArrowDown | Key::ArrowUp) => {
                    if self.march == if *key == Key::ArrowDown { 1 } else { -1 } {
                        self.march = 0;
                    }
                }
                Event::Key {
                    key: Key::A,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.ctrl || modifiers.command => {
                    self.selection = [0, page.chars.len()];
                    self.point = screen.center().x;
                    self.offer = false;
                    self.aim = None;
                }
                Event::Copy
                | Event::Key {
                    key: Key::C,
                    pressed: true,
                    repeat: false,
                    modifiers:
                        Modifiers {
                            ctrl: true,
                            alt: false,
                            ..
                        },
                    ..
                } => {
                    let mut selected = self.selection;
                    selected.sort();
                    let [lo, hi] = selected.map(|n| n.min(page.chars.len()));
                    if lo < hi {
                        ctx.copy_text(
                            page.chars[lo..hi]
                                .iter()
                                .filter(|c| !matches!(**c, '\u{fffc}' | '\u{2060}'))
                                .collect::<String>()
                                .replace('\u{a0}', " "),
                        );
                        if animate {
                            self.copied = Some(now);
                        }
                        self.offer = false;
                    }
                }
                _ => {}
            }
        }
        if !active || !ctx.input(|i| i.focused) {
            self.march = 0;
        }
        let pointer = ctx.input(|i| i.pointer.latest_pos()).or_else(|| {
            events.iter().rev().find_map(|e| match e {
                Event::PointerMoved(p) => Some(*p),
                Event::PointerButton { pos, .. } => Some(*pos),
                _ => None,
            })
        });
        let hover = ctx.input(|i| i.pointer.hover_pos());
        let (press, release, down, click) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
                i.pointer.primary_clicked(),
            )
        });
        let (time, moves) = ctx.input(|i| (i.time, i.events.clone()));
        let aside = moves.iter().rev().find_map(|event| match event {
            Event::PointerButton {
                pos,
                button: PointerButton::Secondary,
                pressed: true,
                ..
            } if !press && !down => Some(*pos),
            _ => None,
        });
        let begun = press || aside.is_some();
        let pointer = aside.or(pointer);
        if let Some(p) = pointer
            && let Some(above) = ctx.layer_id_at(p)
            && above != ui.layer_id()
            && above.id != Id::new("keep")
        {
            self.shut = Some((Rect::from_center_size(p, Vec2::splat(16.)), now));
        }
        let shielded = pointer.is_some_and(|p| {
            self.shut.is_some_and(|(r, at)| {
                r.contains(p) && now.duration_since(at) < Duration::from_millis(500)
            })
        });
        let on_bar = pointer.is_some_and(|p| self.bar.is_some_and(|r| r.contains(p)));
        let on_pill = pointer.is_some_and(|p| self.pill.contains(p));
        let blocked = covered || shielded || on_bar || on_pill;
        let mut twice = false;
        for event in &moves {
            match event {
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    ..
                } => {
                    twice = self
                        .struck
                        .is_some_and(|(at, q)| time - at < 0.5 && q.distance(*pos) < 8.);
                    self.struck = (!blocked).then_some((time, *pos));
                }
                Event::PointerButton { pressed: true, .. } => self.struck = None,
                Event::PointerMoved(pos)
                    if self.struck.is_some_and(|(_, q)| q.distance(*pos) >= 8.) =>
                {
                    self.struck = None;
                }
                _ => {}
            }
        }
        let hollow = |c: char| c.is_whitespace() || matches!(c, '\u{fffc}' | '\u{2060}');
        static CLASSES: std::sync::LazyLock<[regex::Regex; 2]> = std::sync::LazyLock::new(|| {
            [
                r"[\p{Alphabetic}\p{N}\p{M}]",
                concat!(
                    r"[\p{Thai}\p{Lao}\p{Myanmar}\p{Khmer}\p{Han}\p{Hiragana}\p{Katakana}",
                    r"\u{30a0}-\u{30ff}\u{3300}-\u{33ff}\u{f900}-\u{faff}",
                    r"\u{fe30}-\u{fe4f}\u{ff65}-\u{ff9f}]"
                ),
            ]
            .map(|class| regex::Regex::new(class).unwrap())
        });
        let [letters, solid] = &*CLASSES;
        let belongs = |class: &regex::Regex, at: usize| {
            let found = page.chars.get(at);
            found.is_some_and(|c| class.is_match(c.encode_utf8(&mut [0; 4])))
        };
        let within = |at: usize| match page.chars.get(at) {
            Some('\u{2060}') => true,
            Some('\'' | '’' | '-' | '\u{200c}' | '\u{200d}') => {
                at > 0 && belongs(letters, at - 1) && belongs(letters, at + 1)
            }
            _ => belongs(letters, at),
        };
        let footnote = |at: usize| {
            page.raised.binary_search(&at).is_ok()
                && page.chars.get(at).is_some_and(|c| c.is_numeric())
        };
        let column = Rect::from_min_max(
            pos2(
                screen.left()
                    + page
                        .blocks
                        .iter()
                        .map(|b| b.pos.x)
                        .fold(f32::MAX, f32::min)
                        .min(width),
                screen.top(),
            ),
            pos2(
                screen.left()
                    + page
                        .blocks
                        .iter()
                        .map(|b| b.pos.x + b.extent.x.max(b.size.x))
                        .fold(0., f32::max),
                rect.bottom(),
            ),
        );
        let track = height - 80.;
        let length = (track * size.y / (limit + size.y)).max(48.);
        let progress_now = if limit > 0. {
            self.offset as f32 / limit
        } else {
            1.
        };
        self.thumb = Rect::from_min_size(
            pos2(
                screen.right() - 12.,
                screen.top() + 54. + progress_now * (track - length),
            ),
            vec2(6., length),
        );
        let mut hot = false;
        let mut near = false;
        self.offer &= !self.panel;
        if active && !self.panel {
            if begun {
                self.tapped = None;
            }
            if let Some(p) = pointer
                && begun
                && !blocked
            {
                if press && !self.offer && self.offset == f64::from(self.goal) {
                    let mark = self.marks.iter().find(|m| m.1.contains(p));
                    self.tapped = mark.map(|m| m.0);
                }
                self.goal = self.offset as f32;
                self.offset = self.goal.into();
                self.lead = self.offset;
                self.trail = self.offset;
                let foot = p.y >= seek_top;
                let side = !foot && limit > 0. && p.x >= screen.right() - 16.;
                if !foot && !side {
                    self.selecting = true;
                    self.whole = (twice || aside.is_some()).then_some([0; 3]);
                } else if press {
                    let share = if foot {
                        self.seeking = true;
                        (p.x - screen.left()) / width
                    } else {
                        let grip = if self.thumb.y_range().contains(p.y) {
                            p.y - self.thumb.top()
                        } else {
                            length / 2.
                        };
                        self.grip = Some(grip);
                        (p.y - grip - screen.top() - 54.) / (track - length).max(1.)
                    };
                    self.goal = share.clamp(0., 1.) * limit;
                    self.offset = self.goal.into();
                    self.lead = self.offset;
                    self.trail = self.offset;
                    self.instant = now;
                    self.pace = true;
                }
            }
            if !down && !press {
                if (self.seeking || self.grip.is_some()) && release {
                    let snap = edge(self.offset as f32 + lh / 2.);
                    if (snap - self.offset as f32).abs() < lh {
                        self.goal = snap.clamp(0., limit);
                        self.pull = 14.;
                    }
                }
                self.seeking = false;
                self.grip = None;
            }
            if let Some(p) = pointer
                && down
                && (self.seeking || self.grip.is_some())
            {
                let share = if self.seeking {
                    (p.x - screen.left()) / width
                } else {
                    (p.y - self.grip.unwrap_or(0.) - screen.top() - 54.) / (track - length).max(1.)
                };
                self.goal = share.clamp(0., 1.) * limit;
                self.offset = self.goal.into();
                self.lead = self.offset;
                self.trail = self.offset;
            }
            if let Some(p) = pointer
                && self.selecting
                && (down || begun || release)
            {
                let exact = self.offset * f64::from(ratio);
                let shown = sight(exact.round() as f32 / ratio);
                let [first, last] = [shown.start, shown.end];
                let mut point = p - screen.min.to_vec2() + vec2(0., self.offset as f32);
                let mut past = 0.;
                if first > 0 && point.y < lines[first].top {
                    point.y = lines[first].top + 1.;
                    past = -1e6;
                }
                if last < count && point.y >= lines[last - 1].bottom {
                    point.y = lines[last - 1].bottom - 1.;
                    past = 1e6;
                }
                let cell = page.cells.iter().find(|c| c.contains(point));
                let b = lines[shown]
                    .iter()
                    .map(|l| &page.blocks[l.block])
                    .min_by(|a, b| {
                        let [a, b] = [a, b].map(|b| {
                            let size = b.extent.max(b.size);
                            let spare = (b.job.wrap.max_width - size.x).max(0.);
                            let before = match b.job.halign {
                                Align::Min => 0.,
                                Align::Center => spare / 2.,
                                Align::Max => spare,
                            };
                            let from = b.pos - vec2(before, 0.);
                            let to = from + size + vec2(spare, 0.);
                            let gap = (from - point).max(point - to).max(Vec2::ZERO);
                            (cell.is_some_and(|c| !c.contains(b.pos)), gap)
                        });
                        let apart = a.0.cmp(&b.0).then(a.1.y.total_cmp(&b.1.y));
                        apart.then(a.1.x.total_cmp(&b.1.x))
                    })
                    .unwrap();
                let galley = ui.painter().layout_job((*b.job).clone());
                let mut local = point - b.pos - vec2(b.shift, 0.);
                let still = begun || self.struck.is_some();
                if past != 0. && !(still && self.whole.is_some()) {
                    local.x = past;
                }
                let caret = galley.cursor_from_pos(local);
                let cursor = (b.start + caret.index).min(page.chars.len());
                let spot = galley.layout_from_cursor(caret);
                let row = galley.rows.get(spot.row);
                let glyphs = row.map_or(0, |r| r.glyphs.len());
                let across = row.map_or(0., |r| local.x - r.pos.x);
                let ahead =
                    row.is_some_and(|r| spot.column >= glyphs || across < r.x_offset(spot.column));
                let aim = cursor - usize::from(spot.column > 0 && ahead);
                self.aim = Some(aim);
                let mut picked = self.selection;
                picked.sort();
                let again = aside.is_some() && (picked[0]..picked[1]).contains(&aim);
                if begun && !again {
                    self.selection[0] = cursor;
                }
                if !again {
                    self.selection[1] = cursor;
                }
                if let Some(first) = self.whole.as_mut().filter(|_| !again) {
                    let mut found = [first[0], first[1]];
                    if begun || aim != first[2] {
                        let mut core = aim;
                        if begun && !within(aim) {
                            let head = cursor.saturating_sub(spot.column);
                            let span = head..head + glyphs;
                            let beside = row.is_some_and(|r| {
                                across < r.x_offset(0) || across > r.x_offset(glyphs)
                            });
                            let blank = page.chars.get(aim).is_some_and(|c| hollow(*c));
                            core = (1..=if beside || blank { glyphs } else { 1 })
                                .flat_map(|n| [aim.saturating_sub(n), aim + n])
                                .find(|at| {
                                    span.contains(at) && within(*at) && !hollow(page.chars[*at])
                                })
                                .unwrap_or(aim);
                        }
                        found = [core, (core + 1).min(page.chars.len())];
                        let same = |at: usize| within(at) && footnote(at) == footnote(core);
                        if within(core) {
                            while found[0] > 0 && same(found[0] - 1) {
                                found[0] -= 1;
                            }
                            while same(found[1]) {
                                found[1] += 1;
                            }
                        }
                    }
                    if begun {
                        *first = [found[0], found[1], aim];
                    }
                    let [mut from, mut to] = [first[0].min(found[0]), first[1].max(found[1])];
                    while from < to && hollow(page.chars[from]) {
                        from += 1;
                    }
                    while from < to && hollow(page.chars[to - 1]) {
                        to -= 1;
                    }
                    self.selection = [from, to];
                }
            }
            if begun && !on_bar && !shielded {
                self.offer = false;
            }
            if !down && std::mem::take(&mut self.selecting) {
                let mut picked = self.selection;
                picked.sort();
                let [lo, hi] = picked.map(|n| n.min(page.chars.len()));
                let point = pointer.unwrap_or(screen.center());
                if (click || lo == hi)
                    && self.whole.is_none()
                    && let Some(start) = self.tapped.take()
                    && self
                        .marks
                        .iter()
                        .any(|m| m.0 == start && m.1.contains(point))
                {
                    self.selection = [lo; 2];
                    self.think = Some(start);
                } else if (!click || self.whole.is_some())
                    && page.chars[lo..hi].iter().any(|c| !hollow(*c))
                {
                    self.offer = true;
                    self.point = point.x;
                }
            }
            if let Some(p) = hover
                && !blocked
            {
                hot = self.seeking || self.grip.is_none() && p.y >= seek_top;
                near = self.grip.is_some() || !hot && limit > 0. && p.x >= screen.right() - 16.;
                let marked = !near && !down && self.marks.iter().any(|m| m.1.contains(p));
                ctx.set_cursor_icon(if hot || marked {
                    CursorIcon::PointingHand
                } else if !near && column.contains(p) && p.y < rect.bottom() {
                    CursorIcon::Text
                } else {
                    CursorIcon::Default
                });
            }
            hot |= self.seeking;
            near |= self.grip.is_some();
        }
        #[cfg(feature = "isolated")]
        if let Some(device) = self.probe {
            self.offset = (device / ratio).into();
            self.goal = self.offset as f32 + 50.;
            self.lead = self.offset;
            self.trail = self.offset;
            self.pace = false;
            self.ghost = 0.;
        }
        if self.pace {
            let span = now
                .duration_since(self.instant)
                .as_secs_f32()
                .clamp(0.001, 0.04);
            self.instant = now;
            let held = now.duration_since(self.pressed).as_secs_f32();
            if self.march != 0 && held > 0.14 {
                self.adrift = true;
                let brisk = (360. + 240. * (held - 0.14)).min(1150.);
                self.goal = (self.goal + self.march as f32 * brisk * span).clamp(0., limit);
            } else if self.adrift && self.march == 0 {
                self.adrift = false;
                let snap = edge(self.goal + lh / 2.);
                if 0. < self.goal && self.goal < limit && (snap - self.goal).abs() < lh {
                    self.goal = snap.clamp(0., limit);
                }
            }
            let rest = f64::from((self.goal * ratio).round() / ratio);
            let start = self.offset;
            let mut veil = 0f32;
            if self.seeking || self.grip.is_some() {
                veil = 1.;
            } else if self.offset != f64::from(self.goal) || self.trail != f64::from(self.goal) {
                let ease = f64::from(1. - (-self.pull * span).exp());
                let most = f64::from(self.most * span);
                self.lead += ((rest - self.lead) * ease).clamp(-most, most);
                self.trail += (self.lead - self.trail) * ease;
                let stride = (self.trail - self.offset) * ease;
                let least = f64::from(24. * span).min((rest - self.offset).abs());
                self.offset += if stride.abs() < least {
                    least.copysign(rest - self.offset)
                } else {
                    stride
                };
                veil = ((self.offset - start).abs() as f32 / span / 160.).min(1.);
                if (self.offset - rest).abs() < 0.01
                    && (self.lead - rest).abs().max((self.trail - rest).abs()) < 4.
                {
                    self.offset = self.goal.into();
                    self.lead = self.offset;
                    self.trail = self.offset;
                }
            }
            self.ghost += (veil - self.ghost) * (1. - (-24. * span).exp());
            if veil == 0. && self.ghost < 0.01 {
                self.ghost = 0.;
                self.adrift = false;
                self.pace = false;
            }
            ctx.request_repaint();
        }
        if before != self.goal || moved != self.offset {
            self.dirty = Some(now);
        }
        if before != self.goal && (aside.is_none() || blocked) {
            self.offer = false;
        }
        if (leap || self.seeking || self.grip.is_some()) && self.visit.is_some() {
            let k = page
                .lines
                .partition_point(|l| l.top < self.goal - 0.5)
                .min(page.lines.len() - 1);
            self.visit = Some(page.lines[k].start);
            self.landing = self.goal;
        }
        let ink = Color32::from_rgb(a.ink[0], a.ink[1], a.ink[2]);
        let gold = [217, 151, 59];
        let earth = [138, 90, 59];
        let mix = |under: [u8; 3], over: [u8; 3], k: f32| {
            [0, 1, 2].map(|i| (under[i] as f32 * (1. - k) + over[i] as f32 * k).round() as u8)
        };
        let level = |rgb: [u8; 3]| {
            let [r, g, b] = rgb.map(|v| {
                let n = v as f32 / 255.;
                if n <= 0.04045 {
                    n / 12.92
                } else {
                    ((n + 0.055) / 1.055).powf(2.4)
                }
            });
            0.05 + 0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let washes = [0.38, 0.3, 0.22, 0.14];
        let [first, second, third, fourth] = washes.map(|k| mix(a.paper, gold, k));
        let light = [
            a.paper,
            a.ink,
            THEMES[0].2,
            [255, 248, 236],
            [255, 254, 251],
            [4, 4, 4],
            gold,
            earth,
            first,
            second,
            third,
            fourth,
        ]
        .map(level);
        self.ink = if light[0].max(light[1]) / light[0].min(light[1]) >= 4.5 {
            a.ink
        } else {
            [THEMES[0].2, [255, 248, 236], [255, 254, 251], [4, 4, 4]]
                .into_iter()
                .zip(&light[2..])
                .find(|(_, level)| level.max(light[0]) / level.min(light[0]) >= 4.5)
                .map_or([4, 4, 4], |(c, _)| c)
        };
        let [red, green, blue] = self.ink;
        let contrast = |x: f32, y: f32| x.max(y) / x.min(y);
        let own = contrast(light[0], light[1]);
        let floor = if own >= 4.5 { 4.5 } else { own * 0.9 };
        let wash = washes
            .into_iter()
            .zip(&light[8..])
            .find(|(_, level)| contrast(**level, light[1]) >= floor)
            .map_or(0.14, |(k, _)| k);
        let rule = if contrast(light[0], light[7]) >= contrast(light[0], light[6]) {
            earth
        } else {
            gold
        };
        let [brick, coral] = [[154, 56, 36], [226, 138, 106]];
        let dye = if contrast(light[0], level(brick)) >= contrast(light[0], level(coral)) {
            brick
        } else {
            coral
        };
        let clear = |shade: [u8; 3]| contrast(level(shade), light[1]) >= floor;
        let tint = [0.24, 0.2, 0.16, 0.12, 0.08]
            .into_iter()
            .find(|k| clear(mix(a.paper, dye, *k)))
            .unwrap_or(0.04);
        let band = mix(a.paper, dye, tint);
        let veil = washes
            .into_iter()
            .find(|k| *k <= wash && clear(mix(band, gold, *k)))
            .unwrap_or(0.);
        let book = lib.books.iter().find(|b| b.id == self.id);
        let passages = book.map_or(&[][..], |b| &b.passages);
        let ribbon = book.and_then(|b| b.ribbon);
        let ranges: Vec<[usize; 2]> = passages.iter().map(|p| [p.start, p.stop]).collect();
        let t = self.glowed.map_or(1., |at| {
            (now.duration_since(at).as_secs_f32() / 0.22).min(1.)
        });
        let mut ease = 1. - (1. - t).powi(3);
        if let Some(old) = self.ranges.replace(ranges.clone())
            && old != ranges
        {
            let mut cuts: Vec<usize> = old
                .iter()
                .copied()
                .chain(self.glow.iter().map(|g| g.0))
                .flatten()
                .collect();
            cuts.sort_unstable();
            cuts.dedup();
            self.glow = cuts
                .windows(2)
                .filter_map(|cut| {
                    let within = |r: &[usize; 2]| r[0] <= cut[0] && cut[0] < r[1];
                    let past = self.glow.iter().find(|g| within(&g.0)).map_or(0., |g| g.1);
                    let next = f32::from(u8::from(old.iter().any(within)));
                    let strength = past + (next - past) * ease;
                    (strength > 0.).then_some(([cut[0], cut[1]], strength))
                })
                .collect();
            self.glowed = Some(now);
            ease = 0.;
        }
        if !animate || ease >= 1. {
            self.glow.clear();
            self.glowed = None;
            ease = 1.;
        } else {
            ctx.request_repaint();
        }
        let grown = |laid: Option<Instant>| {
            let t = laid.map_or(1., |at| {
                (now.saturating_duration_since(at).as_secs_f32() / 0.48).min(1.)
            });
            1. - (1. - t).powi(3)
        };
        if let Some(old) = self.ribbon.replace(ribbon) {
            if old != ribbon {
                self.loose = old.map(|place| (place, now, grown(self.laid)));
                self.laid = ribbon.map(|_| now);
            }
        } else {
            self.laid = ribbon.map(|_| Instant::now() + Duration::from_millis(220));
        }
        let mut reach = grown(self.laid);
        let faded = self.loose.map_or(1., |(_, at, _)| {
            (now.duration_since(at).as_secs_f32() / 0.2).min(1.)
        });
        if !animate || reach >= 1. {
            self.laid = None;
            reach = 1.;
        }
        if !animate || faded >= 1. {
            self.loose = None;
        }
        if self.laid.is_some() || self.loose.is_some() {
            ctx.request_repaint();
        }
        let ribbons = [
            ribbon.map(|place| (place, 1., reach)),
            self.loose
                .map(|(place, _, reach)| (place, 1. - faded, reach)),
        ];
        let mut selected = self.selection;
        selected.sort();
        let [lo, hi] = selected.map(|n| n.min(page.chars.len()));
        let flash = self.copied.map_or(0., |at| {
            let phase = 7. * now.duration_since(at).as_secs_f32() / 0.24;
            if phase >= 7. {
                0.
            } else {
                (1. + phase) * (-phase).exp()
            }
        });
        if flash > 0. {
            ctx.request_repaint();
        } else {
            self.copied = None;
        }
        let shade =
            Color32::from_rgba_unmultiplied(red, green, blue, (46. + 42. * flash).round() as u8);
        let exact = self.offset * f64::from(ratio);
        let (base, drift) = if self.offset != f64::from(self.goal) {
            (exact.floor(), (exact - exact.floor()) as f32)
        } else {
            (exact.round(), 0.)
        };
        let top = base as f32 / ratio;
        let visible = (drawn(top) * ratio).round() / ratio;
        let painter = ui.painter();
        let layer = ui.layer_id();
        let mut passes = vec![];
        for (strip, strength) in [
            (
                Rect::from_min_size(rect.min, vec2(width, visible.clamp(0., size.y))),
                1f32,
            ),
            (
                Rect::from_min_max(rect.min + vec2(0., visible.max(0.)), rect.max),
                self.ghost,
            ),
        ] {
            if strip.height() > 0. && strength > 0. {
                passes.push((strip, strength));
            }
        }
        let slots: Vec<_> = passes
            .iter()
            .map(|(strip, _)| painter.with_clip_rect(*strip).add(Shape::Noop))
            .collect();
        let first = ctx.graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0));
        let mut chosen = Rect::NOTHING;
        let mut marks = vec![];
        self.spot = None;
        let dict = &mut self.dictionary;
        let mut target = None;
        if !dict.enabled
            || !active
            || blocked
            || self.offer
            || self.panel
            || near
            || down
            || previous != self.offset
            || self.offset != f64::from(self.goal)
            || hover.is_none()
            || ctx.input(|i| !i.focused || i.key_pressed(Key::Escape))
            || events.iter().any(|e| matches!(e, Event::MouseWheel { .. }))
        {
            dict.deadline = None;
            dict.word.clear();
            dict.pending = None;
            dict.result = None;
        } else {
            if events.iter().any(|e| matches!(e, Event::PointerMoved(_))) {
                target = hover;
            }
            if let Some(at) = dict.deadline {
                if now >= at {
                    target = hover;
                    dict.deadline = None;
                } else {
                    ctx.request_repaint_after(at - now);
                }
            }
        }
        let mut word = String::new();
        let mut word_start = 0;
        let mut shown = vec![];
        for (layered, (strip, weight)) in passes.into_iter().enumerate() {
            let mut p = painter.with_clip_rect(strip);
            p.set_opacity(weight);
            let mut washed = vec![];
            let mut bands = vec![];
            let origin = rect.min.to_vec2() - vec2(0., top);
            for c in &page.cells {
                if c.translate(origin).intersects(strip) {
                    p.rect_stroke(
                        c.translate(origin),
                        0,
                        Stroke::new(1f32, ink.gamma_multiply(0.4)),
                        StrokeKind::Inside,
                    );
                }
            }
            for b in &page.blocks {
                let pos = b.pos + origin;
                let tall = b.extent.y.max(b.size.y);
                if pos.y > strip.bottom() + 1. || pos.y + tall < strip.top() - 1. {
                    continue;
                }
                for (name, local) in &b.pictures {
                    let area = local.translate(pos.to_vec2());
                    shown.push(name.clone());
                    if !self.images.contains_key(name) {
                        let Ok(data) = lib.db.query_row(
                            "SELECT data FROM pictures WHERE book=? AND name=?",
                            rusqlite::params![self.id, name],
                            |r| r.get::<_, Vec<u8>>(0),
                        ) else {
                            continue;
                        };
                        if let Ok(img) = image::load_from_memory(&data) {
                            let img = if img.width().max(img.height()) > 2048 {
                                img.thumbnail(2048, 2048)
                            } else {
                                img
                            }
                            .to_rgba8();
                            let color = ColorImage::from_rgba_unmultiplied(
                                [img.width() as usize, img.height() as usize],
                                &img,
                            );
                            self.images.insert(
                                name.clone(),
                                ctx.load_texture(name, color, TextureOptions::LINEAR),
                            );
                        }
                    }
                    if let Some(tex) = self.images.get(name) {
                        p.image(
                            tex.id(),
                            area,
                            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                            Color32::WHITE,
                        );
                    }
                }
                let pos = pos + vec2(b.shift, 0.);
                let galley = p.layout_job((*b.job).clone());
                let mut index = b.start;
                for row in &galley.rows {
                    let y = pos.y + row.pos.y;
                    let end = index + row.glyphs.len();
                    if let Some(pt) = target
                        && strip.contains(pt)
                        && pt.y >= y - 3.
                        && pt.y <= y + row.size.y + 3.
                        && end <= page.chars.len()
                    {
                        let x = pos.x + row.pos.x;
                        static WORD: std::sync::LazyLock<regex::Regex> =
                            std::sync::LazyLock::new(|| {
                                regex::Regex::new(r"[\w'’\u{2060}]").unwrap()
                            });
                        let letter = |at: usize| {
                            WORD.is_match(page.chars[at].encode_utf8(&mut [0; 4]))
                                && page.raised.binary_search(&at).is_err()
                        };
                        let mut start = index + row.char_at(pt.x - x).min(row.glyphs.len());
                        let mut stop = start;
                        while start > b.start && letter(start - 1) {
                            start -= 1;
                        }
                        while stop < page.chars.len() && letter(stop) {
                            stop += 1;
                        }
                        if start < end
                            && stop > index
                            && pt.x >= x + row.x_offset(start.saturating_sub(index)) - 3.
                            && pt.x <= x + row.x_offset(stop.min(end) - index) + 3.
                        {
                            let raw = page.chars[start..stop]
                                .iter()
                                .filter(|c| **c != '\u{2060}')
                                .collect::<String>();
                            let trimmed = raw.trim_matches(['\'', '’']);
                            if trimmed.len() >= 2
                                && trimmed
                                    .bytes()
                                    .all(|c| c.is_ascii_alphabetic() || c == b'\'')
                            {
                                word = trimmed.into();
                                word_start = start;
                            }
                        }
                    }
                    let span = |start: usize, stop: usize| {
                        let x = pos.x + row.pos.x;
                        Rect::from_min_max(
                            pos2(x + row.x_offset(start.saturating_sub(index)), y),
                            pos2(x + row.x_offset(stop.min(end) - index), y + row.size.y),
                        )
                    };
                    let base = (pos.y * ratio).round();
                    let tall = row.size.y * ratio;
                    for passage in passages.iter().filter(|m| m.start < end && m.stop > index) {
                        let area = span(passage.start, passage.stop).intersect(strip);
                        if layered == 0 && area.is_positive() {
                            marks.push((passage.start, area));
                            if self.noted == Some(passage.start) {
                                self.spot = Some(self.spot.map_or(area, |s| s.union(area)));
                            }
                        }
                        let dot = pos2(
                            column.left() - 14.,
                            (base + row.pos.y * ratio + tall / 2.) / ratio,
                        );
                        if passage.start >= index
                            && !passage.thoughts.is_empty()
                            && !self.pill.expand(4.).contains(dot)
                        {
                            p.circle_filled(dot, 3., Color32::from_rgb(rule[0], rule[1], rule[2]));
                            if layered == 0 {
                                marks.push((
                                    passage.start,
                                    Rect::from_center_size(dot, vec2(20., 28.)),
                                ));
                            }
                        }
                    }
                    let mut lined = 0f32;
                    for (place, strength, reach) in ribbons.iter().flatten() {
                        if (index..end).contains(place) && *reach > 0. {
                            lined = lined.max(strength * reach);
                            let spare = (b.job.wrap.max_width - b.extent.x).max(0.);
                            let before = match b.job.halign {
                                Align::Min => 0.,
                                Align::Center => spare / 2.,
                                Align::Max => spare,
                            };
                            let from = rect.left() + b.pos.x - before;
                            let to = from + b.extent.x + spare;
                            let left = ((from - 9.).max(screen.left()) * ratio).round();
                            let right = ((to + 9.).min(screen.right() - 18.) * ratio).round();
                            bands.push((
                                left,
                                left + ((right - left) * reach).round(),
                                base + (row.pos.y * ratio + tall * 0.03).round(),
                                base + (row.pos.y * ratio + tall * 0.97).round(),
                                *strength,
                            ));
                        }
                    }
                    let mut cuts: Vec<usize> = ranges
                        .iter()
                        .copied()
                        .chain(self.glow.iter().map(|g| g.0))
                        .filter(|r| r[0] < end && r[1] > index)
                        .flat_map(|r| [r[0].max(index), r[1].min(end)])
                        .collect();
                    cuts.sort_unstable();
                    cuts.dedup();
                    for cut in cuts.windows(2) {
                        let within = |r: &[usize; 2]| r[0] <= cut[0] && cut[0] < r[1];
                        let past = self.glow.iter().find(|g| within(&g.0)).map_or(0., |g| g.1);
                        let next = f32::from(u8::from(ranges.iter().any(within)));
                        let strength = past + (next - past) * ease;
                        let mut stop = cut[1];
                        while cut[1] == end
                            && stop > cut[0]
                            && page.chars.get(stop - 1).is_some_and(|c| c.is_whitespace())
                        {
                            stop -= 1;
                        }
                        let x = (pos.x * ratio).round() + row.pos.x * ratio;
                        let [left, right] =
                            [cut[0], stop].map(|at| (x + row.x_offset(at - index) * ratio).round());
                        if strength > 0. && right > left {
                            washed.push((
                                left,
                                right,
                                base + (row.pos.y * ratio + tall * 0.09).round(),
                                base + (row.pos.y * ratio + tall * 0.91).round(),
                                strength,
                                wash + (veil - wash) * lined,
                            ));
                        }
                    }
                    if lo < end && hi > index && lo != hi {
                        let area = span(lo, hi);
                        p.rect_filled(area, 0, shade);
                        if layered == 0 && area.intersects(strip) {
                            chosen = chosen.union(area.intersect(strip));
                        }
                    }
                    index = end + usize::from(row.ends_with_newline);
                }
                p.galley(pos, galley, ink);
            }
            let mut mesh = Mesh::default();
            for (left, right, high, low, strength) in bands {
                let height = low - high;
                let notch = (height * 0.32).min(24. * ratio);
                for n in 0..=height as i32 {
                    let top = high - 1. + n as f32;
                    let cover = if n == 0 {
                        drift
                    } else if n == height as i32 {
                        1. - drift
                    } else {
                        1.
                    };
                    let slant = ((top + 0.5 + drift - high) / height * 2. - 1.).abs();
                    let tip = (right - notch * (1. - slant.min(1.))).max(left);
                    let edge = (left + (3.5 * ratio).round()).min(tip.floor());
                    for (from, to, tint) in [
                        (left, edge, 1.),
                        (edge, tip.floor(), tint),
                        (tip.floor(), tip.ceil(), tint * tip.fract()),
                    ] {
                        let alpha = tint * cover * strength;
                        if to > from && alpha > 0. {
                            let [r, g, b] = dye.map(|v| (v as f32 * alpha).round() as u8);
                            mesh.add_colored_rect(
                                Rect::from_min_max(
                                    pos2(from / ratio, top / ratio),
                                    pos2(to / ratio, (top + 1.) / ratio),
                                ),
                                Color32::from_rgba_premultiplied(
                                    r,
                                    g,
                                    b,
                                    (255. * alpha).round() as u8,
                                ),
                            );
                        }
                    }
                }
            }
            for (left, right, high, low, strength, wash) in washed {
                let edge = low - (1.25 * ratio).round().max(1.);
                for (top, bottom, tint, line) in [
                    (high - 1., high, drift, 0.),
                    (high, edge - 1., 1., 0.),
                    (edge - 1., edge, 1. - drift, drift),
                    (edge, low - 1., 0., 1.),
                    (low - 1., low, 0., 1. - drift),
                ] {
                    let [tint, line] = [tint * wash * strength, line * 0.75 * strength];
                    if bottom > top && tint + line > 0. {
                        let [r, g, b] = [0, 1, 2]
                            .map(|i| (gold[i] as f32 * tint + rule[i] as f32 * line).round() as u8);
                        mesh.add_colored_rect(
                            Rect::from_min_max(
                                pos2(left / ratio, top / ratio),
                                pos2(right / ratio, bottom / ratio),
                            ),
                            Color32::from_rgba_premultiplied(
                                r,
                                g,
                                b,
                                (255. * (tint + line)).round() as u8,
                            ),
                        );
                    }
                }
            }
            if !mesh.is_empty() {
                p.set(slots[layered], Shape::mesh(mesh));
            }
        }
        self.marks = marks;
        if let Some(pt) = target
            && (dict.word.is_empty() || word.is_empty() || dict.word_start != word_start)
        {
            dict.word = word;
            dict.pending = None;
            dict.result = None;
            dict.deadline = None;
            if !dict.word.is_empty() {
                dict.word_start = word_start;
                dict.anchor = pt;
                dict.deadline = Some(now + Duration::from_millis(350));
                ctx.request_repaint_after(Duration::from_millis(350));
            }
        }
        let time = ctx.input(|i| i.time);
        if !dict.word.is_empty() {
            let old = dict.bounds;
            dict.show(&ctx, screen, a.zoom);
            if old != dict.bounds && dict.progress > 0. {
                dict.motion = dict.position.map(|(anchor, rect)| (time, anchor, rect));
            }
        }
        if let Some((mut anchor, mut bounds)) = dict.bounds {
            let destination = bounds.min;
            if animate && let Some((start, from, rect)) = dict.motion {
                let t = ((time - start) / 0.18).clamp(0., 1.) as f32;
                if t < 1. {
                    let ease = 1. - (1. - t).powi(3);
                    anchor = from.lerp(anchor, ease);
                    bounds = Rect::from_min_max(
                        rect.min.lerp(bounds.min, ease),
                        rect.max.lerp(bounds.max, ease),
                    );
                    ctx.request_repaint();
                } else {
                    dict.motion = None;
                }
            } else {
                dict.motion = None;
            }
            dict.position = Some((anchor, bounds));
            let visible = !dict.word.is_empty();
            let goal = if visible { 1. } else { 0. };
            if !animate || !active || covered || self.panel || dict.progress == goal {
                dict.progress = goal;
                dict.transition = None;
            } else {
                if dict
                    .transition
                    .is_none_or(|(opening, _, _)| opening != visible)
                {
                    dict.transition = Some((visible, time, dict.progress));
                }
                if let Some((_, start, from)) = dict.transition {
                    let duration = if visible { 0.26 } else { 0.21 };
                    let duration = duration * f64::from((goal - from).abs());
                    let t = ((time - start) / duration).clamp(0., 1.) as f32;
                    dict.progress = from + (goal - from) * t;
                    if t < 1. {
                        ctx.request_repaint();
                    } else {
                        dict.transition = None;
                    }
                }
            }
            let t = dict.progress;
            if t > 0. {
                let mut popup =
                    ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("dictionary")));
                popup.set_opacity(t * t * (3. - 2. * t));
                let expand = t * (2. - t);
                let rect = Rect::from_min_max(
                    anchor.lerp(bounds.min, expand),
                    anchor.lerp(bounds.max, expand),
                );
                for (offset, blur, alpha) in [(18, 40, 36), (2, 4, 15)] {
                    popup.add(
                        epaint::Shadow {
                            offset: [0, offset],
                            blur,
                            spread: 0,
                            color: Color32::from_rgba_unmultiplied(60, 40, 10, alpha),
                        }
                        .as_shape(rect, 12),
                    );
                }
                popup.rect(
                    rect,
                    12,
                    Color32::from_rgb(251, 247, 239),
                    Stroke::new(1f32, Color32::from_rgb(232, 224, 206)),
                    StrokeKind::Inside,
                );
                popup
                    .with_clip_rect(rect.shrink(5.))
                    .extend(dict.card.iter().cloned().map(|mut shape| {
                        shape.translate(bounds.min - destination);
                        shape
                    }));
            } else if !visible {
                dict.bounds = None;
                dict.motion = None;
                dict.position = None;
                dict.card.clear();
                dict.transition = None;
            }
        }
        let last = ctx.graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0));
        self.drift = (drift > 0.).then_some((layer, first, last, -drift / ratio));
        self.images.retain(|name, _| shown.contains(name));
        let progress = if limit > 0. {
            self.offset as f32 / limit
        } else {
            1.
        };
        let left = page.blocks.iter().map(|b| b.pos.x).fold(f32::MAX, f32::min);
        let label = painter.text(
            pos2(screen.left() + left.min(42.), screen.bottom() - 16.),
            Align2::LEFT_BOTTOM,
            format!("{:.0}%", (progress * 100.).round()),
            FontId::new(18., FontFamily::Name("Regular".into())),
            Color32::from_rgba_unmultiplied(red, green, blue, 153),
        );
        self.pill = Rect::NOTHING;
        let ahead = self.landing - self.home;
        let verge = if (-size.y * 3.0..=size.y).contains(&ahead) {
            self.home + ahead.max(0.) + size.y / 2.
        } else {
            f32::INFINITY
        };
        if let Some((_, _, saved)) = self.origin {
            let view = self.offset as f32;
            let away = (view - self.home).abs() > size.y / 2. && view <= verge;
            let id = Id::new(("return", self.id));
            let presence = ctx.animate_bool_with_time_and_easing(
                id,
                away,
                if animate { 0.18 } else { 0. },
                emath::easing::cubic_out,
            );
            if presence > 0. {
                let room = column.left() - screen.left() - 10.;
                let [large, medium, small] = [17., 14., 13.].map(|points| {
                    painter.layout_no_wrap(
                        format!("Back to {:.0}%", (saved * 100.).round()),
                        FontId::new(points, FontFamily::Name("SemiBold".into())),
                        Color32::PLACEHOLDER,
                    )
                });
                let words = if footer > 50. || large.size().x + 10. <= room {
                    large
                } else if medium.size().x + 10. <= room {
                    medium
                } else {
                    small
                };
                let tall = (words.size().y + 11.).round();
                let place = if footer < 50. {
                    let pad = ((room - words.size().x) / 2.).clamp(2., 10.);
                    let wide = words.size().x + pad * 2.;
                    let x = (label.left() - pad).min(column.left() - 6. - wide);
                    Rect::from_min_size(pos2(x, label.top() - 4. - tall), vec2(wide, tall))
                } else {
                    Rect::from_min_size(
                        pos2(label.right() + 14., label.center().y - tall / 2.),
                        vec2(words.size().x + 20., tall),
                    )
                };
                let response = ui
                    .interact(place, id, Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let ready = active && away && !covered;
                let glow = ctx.animate_bool_with_time_and_easing(
                    id.with("glow"),
                    ready && response.hovered(),
                    if animate { 0.12 } else { 0. },
                    emath::easing::cubic_out,
                );
                let push = ctx.animate_bool_with_time_and_easing(
                    id.with("press"),
                    ready && response.is_pointer_button_down_on(),
                    if animate { 0.06 } else { 0. },
                    emath::easing::cubic_out,
                );
                let [fill, tone] = [22. + 18. * glow + 16. * push, 230. + 25. * glow].map(|n| {
                    Color32::from_rgba_unmultiplied(red, green, blue, (n * presence).round() as u8)
                });
                painter.rect_filled(place, 10, fill);
                painter.galley(place.center() - words.size() / 2., words, tone);
                if away {
                    self.pill = place;
                }
                if ready && !shielded && response.clicked() && self.goal != self.home {
                    self.goal = self.home;
                    self.offset = self.offset.clamp(
                        (self.goal - height * 2.).into(),
                        (self.goal + height * 2.).into(),
                    );
                    self.lead = self.offset;
                    self.trail = self.offset;
                    self.pull = 11.;
                    self.most = if (self.goal - self.offset as f32).abs() < height * 1.5 {
                        38.4 * 60.
                    } else {
                        f32::INFINITY
                    };
                    self.instant = now;
                    self.pace = true;
                    self.march = 0;
                    self.adrift = false;
                    self.dirty = Some(now);
                    self.shut = Some((place, now));
                    ctx.request_repaint();
                }
            }
        }
        let foot = f32::from(u8::from(hot));
        let side = f32::from(u8::from(near));
        if self.meter != foot || self.rail != side {
            let span = self
                .tracked
                .map_or(0.006, |t| now.duration_since(t).as_secs_f32());
            self.tracked = Some(now);
            let ease = 1. - (-31. * span).exp();
            self.meter += (foot - self.meter) * ease;
            self.rail += (side - self.rail) * ease;
            if !animate || (foot - self.meter).abs().max((side - self.rail).abs()) < 0.01 {
                self.meter = foot;
                self.rail = side;
                self.tracked = None;
            } else {
                ctx.request_repaint();
            }
        } else {
            self.tracked = None;
        }
        let gray = a.paper == THEMES[0].1;
        let thickness = (1. - self.meter) / ratio + 5. * self.meter;
        let shade = (18. * self.meter).round() as u8;
        painter.rect_filled(
            Rect::from_min_size(
                pos2(screen.left(), screen.bottom() - thickness),
                vec2(width, thickness),
            ),
            0,
            if gray {
                Color32::from_rgb(152 - shade, 157 - shade, 156 - shade)
            } else {
                Color32::from_rgba_unmultiplied(red, green, blue, 40)
            },
        );
        painter.rect_filled(
            Rect::from_min_size(
                pos2(screen.left(), screen.bottom() - thickness),
                vec2((width * progress * ratio).round() / ratio, thickness),
            ),
            0,
            if gray {
                Color32::from_rgb(255, 255, 255)
            } else {
                Color32::from_rgb(red, green, blue)
            },
        );
        if limit > 0. {
            let swell = 3. * self.rail;
            let thumb = Rect::from_min_size(
                pos2(
                    screen.right() - 12.,
                    screen.top() + 54. + progress * (track - length),
                ),
                vec2(6., length),
            );
            painter.rect_filled(
                Rect::from_min_max(thumb.min - vec2(swell, 0.), thumb.max),
                3. + swell / 2.,
                Color32::from_rgba_unmultiplied(
                    red,
                    green,
                    blue,
                    if self.grip.is_some() {
                        185
                    } else {
                        (115. + 35. * self.rail).round() as u8
                    },
                ),
            );
        }
        self.bar = None;
        if self.offer || keep.is_some() || lay {
            let [mut from, mut to] = [lo, hi];
            while from < to && hollow(page.chars[from]) {
                from += 1;
            }
            while from < to && hollow(page.chars[to - 1]) {
                to -= 1;
            }
            let joined = |at: usize| {
                at > 0
                    && within(at - 1)
                    && within(at)
                    && !belongs(solid, at - 1)
                    && !belongs(solid, at)
                    && footnote(at - 1) == footnote(at)
            };
            let mut edges = [from, to];
            while from < to && joined(edges[0]) {
                edges[0] -= 1;
                if page.chars[edges[0]] != '\u{2060}' {
                    from = edges[0];
                }
            }
            while from < to && joined(edges[1]) {
                edges[1] += 1;
                if page.chars[edges[1] - 1] != '\u{2060}' {
                    to = edges[1];
                }
            }
            let (touched, mut list): (Vec<Passage>, Vec<Passage>) = passages
                .iter()
                .cloned()
                .partition(|p| p.start < to && p.stop > from);
            let start = touched.iter().map(|p| p.start).fold(from, usize::min);
            let stop = touched
                .iter()
                .map(|p| p.stop.min(page.chars.len()))
                .fold(to, usize::max);
            let long = stop - start > 5000;
            let line = |at: usize| lines.iter().map(|l| l.start).filter(|n| *n <= at).max();
            let place = self.aim.filter(|_| from < to).and_then(|aim| {
                let aim = aim.clamp(from, to - 1);
                let head = line(aim).unwrap_or(0).max(from);
                let next = lines.iter().map(|l| l.start).filter(|n| *n > aim).min();
                let tail = next.map_or(to, |n| n.min(to));
                let near = (head..=aim).rev().chain(aim..tail);
                near.chain((from..head).rev())
                    .find(|n| !hollow(page.chars[*n]))
            });
            let shown = sight(top);
            let place = place.filter(|at| {
                let rows = lines.iter().enumerate().filter(|(_, l)| l.start <= *at);
                let row = rows.max_by_key(|(_, l)| l.start);
                row.is_some_and(|(n, _)| shown.contains(&n))
            });
            let marked = place.is_some_and(|at| ribbon.is_some_and(|r| line(r) == line(at)));
            if from == to {
                self.offer = false;
                keep = None;
            } else if long && keep.take().is_some() {
                self.offer = true;
            }
            let mut copy = false;
            if self.offer && active && !self.panel && self.offset == f64::from(self.goal) {
                let font = |weight: &str| FontId::new(14., FontFamily::Name(weight.into()));
                let brown = Color32::from_rgb(128, 76, 45);
                let line = Color32::from_rgb(232, 224, 206);
                let notice = painter.layout_no_wrap(
                    if long { "Too long to keep" } else { "" }.into(),
                    font("Medium"),
                    Color32::from_rgb(97, 84, 67),
                );
                let lead = if long { notice.size().x + 28. } else { 0. };
                let mut wide = 4. + lead;
                let mut parts = vec![];
                let mark = if marked {
                    "Remove Mark"
                } else {
                    "I Stopped Here"
                };
                for (name, hint) in [
                    ("Keep", "H"),
                    ("Add Thought", "N"),
                    (mark, "S"),
                    ("Copy", ""),
                ] {
                    let fits = match hint {
                        "S" => place.is_some(),
                        "" => true,
                        _ => !long,
                    };
                    if fits {
                        let text = painter.layout_no_wrap(name.into(), font("SemiBold"), brown);
                        let room = text.size().x + if hint.is_empty() { 24. } else { 48. };
                        parts.push((name, hint, text, wide, room));
                        wide += room;
                    }
                }
                wide += 4.;
                let [ceiling, ground] = [screen.top() + 56., rect.bottom() - 48.];
                let below = (chosen.bottom() + 10.).max(ceiling);
                let above = chosen.top() - 50.;
                let y = if chosen.is_positive() && below <= ground {
                    below
                } else if chosen.is_positive() && above >= ceiling {
                    above
                } else {
                    ground - 4.
                };
                let x = (self.point - wide / 2.)
                    .min(screen.right() - 20. - wide)
                    .max(screen.left() + 12.);
                let [x, y] = [x, y].map(|n| (n * ratio).round() / ratio);
                let bounds = Rect::from_min_size(pos2(x, y), vec2(wide, 40.));
                self.bar = Some(bounds);
                Area::new(Id::new("keep"))
                    .order(Order::Foreground)
                    .fixed_pos(bounds.min)
                    .constrain(false)
                    .fade_in(false)
                    .show(&ctx, |ui| {
                        ui.allocate_rect(bounds, Sense::click());
                        let p = ui.painter();
                        for (offset, blur, alpha) in [(10, 28, 38), (2, 5, 18)] {
                            p.add(
                                epaint::Shadow {
                                    offset: [0, offset],
                                    blur,
                                    spread: 0,
                                    color: Color32::from_rgba_unmultiplied(60, 40, 10, alpha),
                                }
                                .as_shape(bounds, 12),
                            );
                        }
                        p.rect(
                            bounds,
                            12,
                            Color32::from_rgb(251, 247, 239),
                            Stroke::new(1f32, line),
                            StrokeKind::Inside,
                        );
                        let middle = bounds.center().y;
                        p.galley(
                            pos2(bounds.left() + 16., middle - notice.size().y / 2.),
                            notice,
                            brown,
                        );
                        for (name, hint, text, left, room) in parts {
                            if left > 4. {
                                p.vline(
                                    bounds.left() + left,
                                    middle - 10.0..=middle + 10.,
                                    Stroke::new(1f32, line),
                                );
                            }
                            let place = Rect::from_min_size(
                                bounds.min + vec2(left + 2., 4.),
                                vec2(room - 4., 32.),
                            );
                            let r = ui.interact(
                                place.expand2(vec2(2., 4.)),
                                Id::new(("keep", name, lo, hi)),
                                Sense::click(),
                            );
                            let glow = ctx.animate_bool_with_time_and_easing(
                                r.id.with("glow"),
                                r.hovered(),
                                if animate { 0.12 } else { 0. },
                                emath::easing::cubic_out,
                            );
                            let push = ctx.animate_bool_with_time_and_easing(
                                r.id.with("press"),
                                r.is_pointer_button_down_on(),
                                if animate { 0.06 } else { 0. },
                                emath::easing::cubic_out,
                            );
                            if glow > 0. || push > 0. {
                                p.rect_filled(
                                    place,
                                    9,
                                    Color32::from_rgba_unmultiplied(
                                        103,
                                        65,
                                        33,
                                        (26. * glow + 30. * push).round() as u8,
                                    ),
                                );
                            }
                            let at = pos2(place.left() + 10., middle - text.size().y / 2.);
                            let key = Rect::from_center_size(
                                pos2(at.x + text.size().x + 15.5, middle),
                                vec2(17., 17.),
                            );
                            p.galley(at, text, brown);
                            if !hint.is_empty() {
                                p.rect_stroke(
                                    key,
                                    4,
                                    Stroke::new(1f32, Color32::from_rgb(219, 204, 178)),
                                    StrokeKind::Inside,
                                );
                                p.text(
                                    key.center(),
                                    Align2::CENTER_CENTER,
                                    hint,
                                    FontId::new(11., FontFamily::Name("Medium".into())),
                                    Color32::from_rgb(128, 96, 68),
                                );
                            }
                            if r.clicked() && !shielded {
                                match hint {
                                    "" => copy = true,
                                    "S" => lay = true,
                                    _ => keep = Some(hint == "N"),
                                }
                                self.shut = Some((bounds, now));
                                ctx.request_repaint();
                            }
                        }
                    });
            }
            if copy {
                ctx.copy_text(
                    page.chars[lo..hi]
                        .iter()
                        .filter(|c| !matches!(**c, '\u{fffc}' | '\u{2060}'))
                        .collect::<String>()
                        .replace('\u{a0}', " "),
                );
                if animate {
                    self.copied = Some(now);
                }
                self.offer = false;
            }
            if let Some(think) = keep {
                let text: String = page.chars[start..stop]
                    .iter()
                    .filter(|c| !matches!(**c, '\u{fffc}' | '\u{2060}'))
                    .collect::<String>()
                    .replace('\u{a0}', " ");
                let words = text
                    .split('\n')
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                let mut thoughts: Vec<_> = touched
                    .iter()
                    .flat_map(|p| p.thoughts.iter().cloned())
                    .collect();
                thoughts.sort_by_key(|t| t.0);
                let whole = touched.iter().any(|p| [p.start, p.stop] == [start, stop]);
                let today = lib.db.query_row(TODAY, [], |r| r.get::<_, i64>(0));
                let result = today.map_err(Into::into).and_then(|today| {
                    if whole {
                        return Ok(());
                    }
                    list.push(Passage {
                        start,
                        stop,
                        words,
                        thoughts,
                        kept: touched.iter().map(|p| p.kept).fold(today, i64::min),
                        seen: touched.iter().map(|p| p.seen).fold(0, i64::max),
                        resting: !touched.is_empty() && touched.iter().all(|p| p.resting),
                    });
                    list.sort_by_key(|p| p.start);
                    lib.update(self.id, Change::Passages(list))
                });
                if let Some((_, at)) = self.shut.as_mut().filter(|s| s.1 == now) {
                    *at = Instant::now();
                }
                match result {
                    Ok(()) => {
                        self.selection = [0; 2];
                        self.selecting = false;
                        self.offer = false;
                        self.think = think.then_some(start);
                    }
                    Err(e) => {
                        self.fault = Some(format!("Couldn’t keep this passage\n{e:#}"));
                        self.offer = true;
                        self.bar = None;
                    }
                }
                ctx.request_repaint();
            } else if lay && let Some(place) = place {
                let change = Change::Ribbon((!marked).then_some(place));
                let result = lib.update(self.id, change);
                if let Some((_, at)) = self.shut.as_mut().filter(|s| s.1 == now) {
                    *at = Instant::now();
                }
                if let Err(e) = result {
                    let action = if marked {
                        "remove this mark"
                    } else {
                        "mark this line"
                    };
                    self.fault = Some(format!("Couldn’t {action}\n{e:#}"));
                    self.offer = true;
                    self.bar = None;
                } else {
                    self.selection = [0; 2];
                    self.selecting = false;
                    self.offer = false;
                }
                ctx.request_repaint();
            }
            if self.offer && active && !self.panel && self.fault.is_none() {
                self.bar.get_or_insert(Rect::NOTHING);
            }
        }
        if let Some(start) = self.dirty {
            let due = self
                .retry
                .unwrap_or(start)
                .max(start + Duration::from_millis(150));
            if now < due {
                ctx.request_repaint_after(due - now);
            } else if let Err(e) = self.save(lib) {
                ctx.request_repaint_after(Duration::from_secs(10));
                if self.retry.replace(now + Duration::from_secs(10)).is_none() {
                    return Err(e);
                }
            }
        }
        Ok(())
    }
}
