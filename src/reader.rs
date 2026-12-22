use crate::{
    import::{ATTR, TOKENS},
    library::{Change, Library},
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
    #[cfg(feature = "isolated")]
    pub probe: Option<f32>,
}
impl Reader {
    pub fn open(lib: &mut Library, id: i64) -> Result<Self> {
        let (title, src, anchor, shift) = lib.db.query_row(
            "SELECT title,content,anchor,shift FROM books WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let greeting = lib.books.iter().any(|b| b.id == id && b.progress.is_none());
        lib.update(id, Change::Open)?;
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
            #[cfg(feature = "isolated")]
            probe: None,
        })
    }
    pub fn save(&mut self, lib: &mut Library) -> Result<()> {
        if self.dirty.is_none() {
            return Ok(());
        }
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
        lib.update(
            self.id,
            Change::Position(self.anchor, self.shift, progress.into()),
        )?;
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
            self.page = Page::new(&ctx, &self.src, size, *a, [left, right])?;
            self.page_is_new = false;
            let line = self
                .page
                .lines
                .iter()
                .filter(|l| l.anchor <= self.anchor)
                .max_by_key(|l| l.anchor)
                .unwrap_or(&self.page.lines[0]);
            self.goal =
                (line.top + self.shift.min(line.bottom - line.top)).clamp(0., self.page.limit);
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
        for event in &events {
            match event {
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
                } if modifiers.ctrl || modifiers.command => self.selection = [0, page.chars.len()],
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
        let (press, release, down, double) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
                i.pointer.button_double_clicked(PointerButton::Primary),
            )
        });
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
        if active && !self.panel {
            if let Some(p) = pointer
                && (press || double)
                && !covered
            {
                self.goal = self.offset as f32;
                self.offset = self.goal.into();
                self.lead = self.offset;
                self.trail = self.offset;
                let foot = p.y >= seek_top;
                let side = !foot && limit > 0. && p.x >= screen.right() - 16.;
                if foot || side {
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
                } else {
                    self.selecting = true;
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
                && (down || press || double)
            {
                let point = p - screen.min.to_vec2() + vec2(0., self.offset as f32);
                let b = page
                    .blocks
                    .iter()
                    .min_by(|a, b| {
                        let distance = |b: &Block| {
                            Rect::from_min_size(b.pos, b.extent.max(b.size))
                                .distance_sq_to_pos(point)
                        };
                        distance(a).total_cmp(&distance(b))
                    })
                    .unwrap();
                let galley = ui.painter().layout_job((*b.job).clone());
                let local = point - b.pos - vec2(b.shift, 0.);
                let cursor = (b.start + galley.cursor_from_pos(local).index).min(page.chars.len());
                if press {
                    self.selection[0] = cursor;
                }
                self.selection[1] = cursor;
                if double {
                    self.selection = [cursor; 2];
                    let letter = |c: char| c.is_alphanumeric() || c == '\u{2060}';
                    while self.selection[0] > 0 && letter(page.chars[self.selection[0] - 1]) {
                        self.selection[0] -= 1;
                    }
                    while self.selection[1] < page.chars.len()
                        && letter(page.chars[self.selection[1]])
                    {
                        self.selection[1] += 1;
                    }
                }
            }
            if !down {
                self.selecting = false;
            }
            if let Some(p) = hover
                && !covered
            {
                hot = self.seeking || self.grip.is_none() && p.y >= seek_top;
                near = self.grip.is_some() || !hot && limit > 0. && p.x >= screen.right() - 16.;
                ctx.set_cursor_icon(if hot {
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
        let ink = Color32::from_rgb(a.ink[0], a.ink[1], a.ink[2]);
        let light = [
            a.paper,
            a.ink,
            THEMES[0].2,
            [255, 248, 236],
            [255, 254, 251],
            [4, 4, 4],
        ]
        .map(|rgb| {
            let [r, g, b] = rgb.map(|v| {
                let n = v as f32 / 255.;
                if n <= 0.04045 {
                    n / 12.92
                } else {
                    ((n + 0.055) / 1.055).powf(2.4)
                }
            });
            0.05 + 0.2126 * r + 0.7152 * g + 0.0722 * b
        });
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
        let fold = top + size.y;
        let cut = &lines[lines.partition_point(|l| l.bottom <= fold).min(count - 1)];
        let visible = if cut.top - 1. < fold
            && fold < cut.bottom - 1.5
            && (cut.bottom - cut.top < size.y / 3. || fold - cut.top < lh * 2.)
        {
            cut.top - 1. - top
        } else {
            size.y
        };
        let visible = (visible * ratio).round() / ratio;
        let painter = ui.painter();
        let layer = ui.layer_id();
        let first = ctx.graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0));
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
        let dict = &mut self.dictionary;
        let mut target = None;
        if !dict.enabled
            || !active
            || covered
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
        for (strip, weight) in passes {
            let mut p = painter.with_clip_rect(strip);
            p.set_opacity(weight);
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
                    if lo < end && hi > index && lo != hi {
                        let x = pos.x + row.pos.x;
                        p.rect_filled(
                            Rect::from_min_max(
                                pos2(x + row.x_offset(lo.saturating_sub(index)), y),
                                pos2(x + row.x_offset(hi.min(end) - index), y + row.size.y),
                            ),
                            0,
                            shade,
                        );
                    }
                    index = end + usize::from(row.ends_with_newline);
                }
                p.galley(pos, galley, ink);
            }
        }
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
        painter.text(
            pos2(screen.left() + left.min(42.), screen.bottom() - 16.),
            Align2::LEFT_BOTTOM,
            format!("{:.0}%", (progress * 100.).round()),
            FontId::new(18., FontFamily::Name("Regular".into())),
            Color32::from_rgba_unmultiplied(red, green, blue, 153),
        );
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
