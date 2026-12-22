use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use encoding_rs::{Encoding, WINDOWS_1251};
use html_escape::{decode_html_entities as decode, encode_text};
use percent_encoding::percent_decode_str;
use regex::Regex;
use std::{
    collections::HashMap,
    io::{Cursor, Read},
    sync::LazyLock,
};

pub struct Publication {
    pub title: String,
    pub author: String,
    pub cover: Option<Vec<u8>>,
    pub content: String,
    pub pictures: Vec<Vec<u8>>,
}
pub static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<!--.*?-->|<!\[CDATA\[.*?\]\]>|<(?:[^<>"']|"[^"]*"|'[^']*')*>|[^<]+|<"#)
        .unwrap()
});
pub static ATTR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
static LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)(?:encoding|charset)\s*=\s*["']?\s*([\w.:-]+)"#).unwrap());
static NOTES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)/\*.*?\*/|<!--|-->|<!\[CDATA\[|\]\]>").unwrap());
static WHITE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t\r\n\x0c]+").unwrap());
static BODIES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<(?:\w+:)?body\b[^>]*>(.*?)(?:</(?:\w+:)?body\s*>|\z)").unwrap()
});
static BINARY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<(?:\w+:)?binary\b[^>]*?\bid\s*=\s*["']([^"']+)["'][^>]*>([^<]+)"#).unwrap()
});

#[derive(Default, Clone)]
struct Style {
    kind: String,
    skip: bool,
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    mono: bool,
    script: &'static str,
    pre: bool,
    number: Option<u32>,
}
impl Publication {
    pub fn new(bytes: &[u8], fallback: &str) -> Result<Self> {
        let fb = !bytes.starts_with(b"PK");
        let text = |raw: &[u8]| -> String {
            if let Some((enc, _)) = Encoding::for_bom(raw) {
                return enc.decode(raw).0.into_owned();
            }
            if let Ok(s) = std::str::from_utf8(raw) {
                return s.to_owned();
            }
            let head = String::from_utf8_lossy(&raw[..raw.len().min(1024)]);
            let enc = LABEL
                .captures(&head)
                .and_then(|c| Encoding::for_label(c[1].as_bytes()))
                .unwrap_or(WINDOWS_1251);
            enc.decode(raw).0.into_owned()
        };
        let resolve = |base: &str, link: &str| {
            let link = percent_decode_str(link.split('#').next().unwrap_or(""))
                .decode_utf8_lossy()
                .replace('\\', "/");
            let mut parts = if link.starts_with('/') {
                vec![]
            } else {
                base.split('/').collect::<Vec<_>>()
            };
            parts.pop();
            for part in link.split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        parts.pop();
                    }
                    _ => parts.push(part),
                }
            }
            parts.join("/").to_lowercase()
        };
        let fields = |s: &str| {
            ATTR.captures_iter(s)
                .map(|c| {
                    (
                        c[1].to_lowercase(),
                        decode(c.get(2).or(c.get(3)).unwrap().as_str()).into_owned(),
                    )
                })
                .collect::<HashMap<_, _>>()
        };
        let entries = |s: &str, tag: &str| -> Vec<String> {
            let re = Regex::new(&format!(
                r"(?is)<(?:\w+:)?{tag}\b[^>]*>(.*?)</(?:\w+:)?{tag}\s*>"
            ))
            .unwrap();
            re.captures_iter(s).map(|c| c[1].to_owned()).collect()
        };
        let plain = |s: &str| {
            TOKENS
                .find_iter(s)
                .filter_map(|m| {
                    let a = m.as_str();
                    if a.starts_with("<![CDATA[") && a.ends_with("]]>") {
                        Some(&a[9..a.len() - 3])
                    } else if a.starts_with('<') {
                        None
                    } else {
                        Some(a)
                    }
                })
                .flat_map(str::split_whitespace)
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut store = HashMap::new();
        let mut chapters = vec![];
        let mut sheets = HashMap::new();
        let mut front = String::new();
        let names;
        let mut authors = vec![];
        let mut archive = None;
        let mut files = HashMap::new();
        let mut total = 0u64;
        if fb {
            let src = text(bytes);
            let about = entries(&src, "title-info")
                .into_iter()
                .next()
                .unwrap_or_default();
            names = entries(&about, "book-title");
            for a in entries(&about, "author") {
                let mut author = ["first-name", "middle-name", "last-name"]
                    .into_iter()
                    .flat_map(|p| entries(&a, p))
                    .collect::<Vec<_>>()
                    .join(" ");
                if author.trim().is_empty() {
                    author = entries(&a, "nickname").join(" ");
                }
                authors.push(author);
            }
            for b in BINARY.captures_iter(&src) {
                if let Ok(data) = STANDARD.decode(b[2].split_ascii_whitespace().collect::<String>())
                {
                    store.insert(decode(&b[1]).into_owned(), data);
                }
            }
            if let Some(cover) = entries(&about, "coverpage").first()
                && let Some((_, v)) = fields(cover).into_iter().find(|(k, _)| k.ends_with("href"))
            {
                front = v.trim_start_matches('#').to_owned();
            }
            for body in BODIES.captures_iter(&src) {
                chapters.push((String::new(), body[1].to_owned(), vec![]));
            }
        } else {
            let mut zip =
                zip::ZipArchive::new(Cursor::new(bytes)).context("The EPUB archive is damaged.")?;
            ensure!(zip.len() < 100000, "Too many files in EPUB");
            for name in zip.file_names() {
                files.insert(
                    percent_decode_str(name).decode_utf8_lossy().to_lowercase(),
                    name.to_owned(),
                );
            }
            let mut read = |key: &str| -> Result<String> {
                let Some(name) = files.get(key) else {
                    return Ok(String::new());
                };
                let mut raw = vec![];
                let n = zip
                    .by_name(name)?
                    .take(64 * 1024 * 1024 + 1)
                    .read_to_end(&mut raw)?;
                total += n as u64;
                ensure!(
                    n <= 64 * 1024 * 1024 && total <= 512 * 1024 * 1024,
                    "EPUB expansion limit exceeded"
                );
                Ok(text(&raw))
            };
            let locks = read("meta-inf/encryption.xml")?.to_lowercase();
            ensure!(
                !locks.contains("cipherreference")
                    || ![".xhtml", ".html", ".htm", ".xml"]
                        .iter()
                        .any(|x| locks.contains(x)),
                "This book is copy-protected."
            );
            let container = read("meta-inf/container.xml")?;
            let roots = TOKENS
                .find_iter(&container)
                .filter_map(|m| fields(m.as_str()).remove("full-path"))
                .map(|s| resolve("", &s))
                .filter(|s| files.contains_key(s))
                .collect::<Vec<_>>();
            let root = roots
                .iter()
                .find(|s| s.ends_with(".opf"))
                .or(roots.first())
                .or_else(|| files.keys().filter(|k| k.ends_with(".opf")).min())
                .context("Missing EPUB package")?
                .clone();
            let pkg = read(&root)?;
            names = entries(&pkg, "title");
            authors = entries(&pkg, "creator");
            let mut manifest = HashMap::new();
            let mut order = vec![];
            let mut pointer = String::new();
            let mut covers = vec![];
            for m in TOKENS.find_iter(&pkg) {
                let t = m.as_str();
                if !t.starts_with('<') || t.starts_with("</") || t.starts_with("<!") {
                    continue;
                }
                let tag = t[1..]
                    .split([' ', '\t', '\r', '\n', '>', '/'])
                    .next()
                    .unwrap_or("")
                    .rsplit(':')
                    .next()
                    .unwrap_or("");
                let a = fields(t);
                match tag {
                    "meta" if a.get("name").is_some_and(|x| x == "cover") => {
                        pointer = a.get("content").cloned().unwrap_or_default()
                    }
                    "itemref" => {
                        if let Some(id) = a.get("idref") {
                            order.push(id.clone())
                        }
                    }
                    "item" => {
                        if let (Some(id), Some(link)) = (a.get("id"), a.get("href")) {
                            let key = resolve(&root, link);
                            if a.get("media-type").is_some_and(|x| x.starts_with("image/")) {
                                covers.push((
                                    id.clone(),
                                    key.clone(),
                                    a.get("properties")
                                        .is_some_and(|s| s.contains("cover-image")),
                                ));
                            }
                            manifest.insert(id.clone(), key);
                        }
                    }
                    _ => {}
                }
            }
            for (id, key, explicit) in covers {
                if explicit {
                    front = key;
                    break;
                }
                if id == pointer
                    || front.is_empty() && (key.contains("cover") || id.contains("cover"))
                {
                    front = key;
                }
            }
            for id in order {
                let Some(key) = manifest.get(&id) else {
                    continue;
                };
                ensure!(files.contains_key(key), "Missing chapter {key}");
                let src = read(key)?;
                let mut links = vec![];
                for m in TOKENS
                    .find_iter(&src)
                    .filter(|m| m.as_str().starts_with("<link"))
                {
                    if let Some(link) = fields(m.as_str())
                        .get("href")
                        .filter(|s| s.to_lowercase().ends_with(".css"))
                    {
                        let link = resolve(key, link);
                        if !sheets.contains_key(&link) {
                            sheets.insert(link.clone(), read(&link).unwrap_or_default());
                        }
                        links.push(link);
                    }
                }
                chapters.push((key.clone(), src, links));
            }
            archive = Some(zip);
        }
        let mut image_bytes = |key: &str| -> Result<Vec<u8>> {
            if let Some(raw) = store.get(key) {
                return Ok(raw.clone());
            }
            let mut raw = vec![];
            if let (Some(zip), Some(name)) = (&mut archive, files.get(key)) {
                let whole = zip
                    .by_name(name)
                    .is_ok_and(|f| f.take(64 * 1024 * 1024 + 1).read_to_end(&mut raw).is_ok());
                total += raw.len() as u64;
                ensure!(
                    raw.len() <= 64 * 1024 * 1024 && total <= 512 * 1024 * 1024,
                    "EPUB image limit exceeded"
                );
                if !whole {
                    raw.clear();
                }
            }
            Ok(raw)
        };
        let mut cover = image_bytes(&front)?;
        let mut pictures = vec![];
        let mut seen = HashMap::new();
        let mut content = String::new();
        let mut readable = false;
        let mut gap = false;
        let mut css: HashMap<String, String> = HashMap::new();
        let mut styled = (vec![], vec![]);
        for (path, src, links) in chapters {
            let inside = if !fb && src.contains("<style") {
                entries(&src, "style")
            } else {
                vec![]
            };
            let looks = (links, inside);
            if looks != styled {
                css.clear();
                for sheet in looks.0.iter().filter_map(|k| sheets.get(k)).chain(&looks.1) {
                    let mut nested = false;
                    for rule in NOTES.replace_all(sheet, "").split('}') {
                        let Some((selector, decl)) = rule.split_once('{') else {
                            nested = false;
                            continue;
                        };
                        nested |= decl.contains('{')
                            && selector
                                .rsplit(';')
                                .next()
                                .is_some_and(|s| s.trim().starts_with('@'));
                        if !nested {
                            for key in selector.split([',', ';']) {
                                let rules = css.entry(key.trim().to_owned()).or_default();
                                rules.push_str(&decl.to_lowercase());
                                rules.push(';');
                            }
                        }
                    }
                }
                styled = looks;
            }
            let body = BODIES
                .captures(&src)
                .and_then(|c| c.get(1))
                .map_or(src.as_str(), |m| m.as_str());
            let mut stack = vec![(String::new(), Style::default())];
            let mut line = String::new();
            let mut kind = String::new();
            let mut spaced = false;
            let mut mark = 0;
            let mut big = 0;
            gap |= !content.is_empty();
            for part in TOKENS.find_iter(body).map(Some).chain([None]) {
                if part.is_none() {
                    stack.truncate(1);
                }
                let part = part.map_or("<p>", |m| m.as_str());
                let style = &stack.last().unwrap().1;
                let raw = part.starts_with("<![CDATA[") && part.ends_with("]]>");
                if raw || !part.starts_with('<') || part == "<" {
                    if style.skip {
                        continue;
                    }
                    let value = if raw {
                        (&part[9..part.len() - 3]).into()
                    } else {
                        decode(part)
                    };
                    let value = value
                        .replace(
                            [
                                '\u{ad}', '\u{200b}', '\u{2060}', '\u{fe0e}', '\u{fe0f}',
                                '\u{feff}',
                            ],
                            "",
                        )
                        .replace('\u{202f}', "\u{a0}")
                        .replace('\u{2003}', "\u{a0}\u{a0}");
                    let words = if style.pre {
                        value.replace('\r', "").replace(' ', "\u{a0}")
                    } else {
                        WHITE.replace_all(&value, " ").into_owned()
                    };
                    let words = if line.is_empty() || spaced {
                        words.trim_start_matches(' ')
                    } else {
                        &words
                    };
                    if words.is_empty() {
                        continue;
                    }
                    let shown = words.trim().chars().count();
                    if line.is_empty() {
                        big = 0;
                    }
                    if line.is_empty()
                        || kind == "large" && big < 4 && shown > 0
                        || line.len() == mark && style.kind.starts_with('h')
                    {
                        kind = style.kind.clone();
                    }
                    big += shown;
                    spaced = words.ends_with(' ');
                    readable |= shown > 0;
                    let mut piece = encode_text(words).replace('\n', "<br/>");
                    for (yes, tag) in [
                        (style.bold, "b"),
                        (style.italic, "i"),
                        (style.strike, "s"),
                        (style.underline, "u"),
                        (style.mono, "code"),
                        (!style.script.is_empty(), style.script),
                    ] {
                        if yes {
                            piece = format!("<{tag}>{piece}</{tag}>");
                        }
                    }
                    line.push_str(&piece);
                    continue;
                }
                if part.starts_with("<!") || part.starts_with("<?") {
                    continue;
                }
                let end = part.starts_with("</");
                let head = part
                    .trim_start_matches(['<', '/'])
                    .split([' ', '\t', '\n', '\r', '/', '>'])
                    .next()
                    .unwrap_or("");
                let tag = head.rsplit(':').next().unwrap_or("").to_ascii_lowercase();
                let t = tag.as_str();
                let a = if !end && part.contains('=') {
                    fields(part)
                } else {
                    HashMap::new()
                };
                let mut next = style.clone();
                let mut inline = String::new();
                if let Some(classes) = a.get("class") {
                    for name in classes.split_whitespace() {
                        for label in [format!(".{name}"), format!("{t}.{name}")] {
                            if let Some(d) = css.get(&label) {
                                inline.push_str(d);
                                inline.push(';');
                            }
                        }
                    }
                }
                if let Some(d) = a.get("style") {
                    inline.push_str(&d.to_lowercase());
                }
                next.skip |= matches!(
                    t,
                    "head" | "script" | "rt" | "rp" | "template" | "audio" | "video"
                ) || !fb
                    && matches!(t, "title" | "style" | "annotation" | "annotation-xml")
                    || a.contains_key("hidden")
                    || a.get("epub:type")
                        .is_some_and(|s| matches!(s.as_str(), "landmarks" | "page-list"));
                let mut block = false;
                let mut hide = false;
                for rule in inline.split(';') {
                    if let Some((key, v)) = rule.split_once(':') {
                        let v = v.trim().trim_end_matches("!important").trim();
                        match key.trim() {
                            "display" => {
                                hide = v == "none";
                                block = v == "block";
                            }
                            "font-weight" => {
                                next.bold =
                                    v == "bold" || v.parse::<u16>().unwrap_or_default() >= 600
                            }
                            "font-style" => next.italic = matches!(v, "italic" | "oblique"),
                            "text-decoration" => {
                                next.underline = v.contains("underline");
                                next.strike = v.contains("line-through");
                            }
                            "vertical-align" if v == "super" => next.script = "sup",
                            "vertical-align" if v == "sub" => next.script = "sub",
                            "text-align" if matches!(v, "center" | "right") => next.kind = v.into(),
                            "font-size"
                                if matches!(
                                    v,
                                    "x-large" | "xx-large" | "2em" | "1.5em" | "150%" | "200%"
                                ) =>
                            {
                                next.kind = "large".into()
                            }
                            _ => {}
                        }
                    }
                }
                next.skip |= hide;
                if let Some(v) = a
                    .get("align")
                    .filter(|v| matches!(v.as_str(), "center" | "right"))
                {
                    next.kind = v.clone();
                }
                let mut pic = String::new();
                let mut tall = false;
                if !next.skip
                    && !end
                    && matches!(t, "image" | "img")
                    && let Some(link) = a
                        .iter()
                        .find_map(|(k, v)| (k == "src" || k.ends_with("href")).then_some(v))
                {
                    let key = if fb {
                        link.trim_start_matches('#').to_owned()
                    } else {
                        resolve(&path, link)
                    };
                    if !seen.contains_key(&key) {
                        let data = image_bytes(&key)?;
                        let dims = image::ImageReader::new(Cursor::new(&data))
                            .with_guessed_format()?
                            .into_dimensions()
                            .ok()
                            .filter(|&(w, h)| {
                                w > 2 && h > 2 && u64::from(w) * u64::from(h) <= 64_000_000
                            });
                        if dims.is_some() {
                            pictures.push(data);
                        }
                        seen.insert(key.clone(), dims.map(|(w, h)| (pictures.len(), w, h)));
                    }
                    if let Some(&Some((id, w, h))) = seen.get(&key) {
                        let height = a
                            .get("height")
                            .and_then(|s| s.parse::<f32>().ok())
                            .map_or(h as f32, |n| (n * 1.5).min(h as f32));
                        tall = height > 40.;
                        pic = format!(
                            r#"<img src="{id}" width="{:.0}" height="{height:.0}"/>"#,
                            w as f32 * height / h as f32
                        );
                    }
                }
                block |= matches!(
                    t,
                    "p" | "div"
                        | "section"
                        | "article"
                        | "aside"
                        | "header"
                        | "footer"
                        | "nav"
                        | "main"
                        | "body"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "ul"
                        | "ol"
                        | "li"
                        | "dl"
                        | "dt"
                        | "dd"
                        | "blockquote"
                        | "figure"
                        | "figcaption"
                        | "pre"
                        | "table"
                        | "thead"
                        | "tbody"
                        | "tfoot"
                        | "caption"
                        | "tr"
                        | "td"
                        | "th"
                        | "hr"
                        | "address"
                        | "center"
                        | "form"
                        | "fieldset"
                        | "details"
                        | "summary"
                        | "title"
                        | "subtitle"
                        | "epigraph"
                        | "annotation"
                        | "poem"
                        | "stanza"
                        | "v"
                        | "text-author"
                        | "date"
                        | "empty-line"
                );
                let held = mark > 0
                    && line.len() == mark
                    && !(tall || t == "table" || end && matches!(t, "li" | "ul" | "ol"));
                if !next.skip && (block || tall) && !held {
                    let mut words = line.trim_end();
                    while let Some(s) = words.strip_suffix("<br/>") {
                        words = s.trim_end();
                    }
                    if !words.is_empty() {
                        if gap && !content.is_empty() && kind != "cell" {
                            content.push_str(r#"<p class="gap">&nbsp;</p>"#);
                        }
                        gap = false;
                        if kind.is_empty() {
                            content.push_str("<p>")
                        } else {
                            let kind = if kind == "large" { "h2" } else { &kind };
                            content.push_str(&format!("<p class=\"{kind}\">"));
                        }
                        content.push_str(words);
                        content.push_str("</p>");
                    } else if t == "empty-line"
                        || line.contains("<br/>")
                        || t == "p" && end && !line.is_empty()
                    {
                        gap = true;
                    }
                    line.clear();
                    mark = 0;
                }
                if line.is_empty() {
                    kind = style.kind.clone();
                    big = 0;
                }
                if !pic.is_empty() {
                    if tall {
                        if content.is_empty() && cover.is_empty() {
                            cover = pictures[0].clone();
                        }
                        content.push_str(&format!("<p class=\"picture\">{pic}</p>"));
                    } else {
                        line.push_str(&pic);
                        spaced = false;
                    }
                }
                if !next.skip
                    && matches!(t, "table" | "tr" | "td" | "th")
                    && !(t == "table" && part.ends_with("/>"))
                    && stack.iter().filter(|(k, _)| k == "table").count()
                        == usize::from(end || t != "table")
                {
                    let tag = if t == "th" { "td" } else { t };
                    if end {
                        content.push_str(&format!("</{tag}>"));
                    } else if t == "table" {
                        content.push_str(r#"<table border="1" cellspacing="0" cellpadding="10">"#);
                    } else {
                        content.push_str(&format!("<{tag}>"));
                    }
                }
                if t == "q" && !next.skip {
                    line.push(if end { '”' } else { '“' });
                    spaced = false;
                }
                if end {
                    if let Some(n) = stack.iter().rposition(|(k, _)| k == t).filter(|n| *n > 0) {
                        stack.truncate(n);
                    }
                    continue;
                }
                match t {
                    "b" | "strong" | "dt" | "caption" => next.bold = true,
                    "i" | "em" | "emphasis" | "dfn" | "var" => next.italic = true,
                    "s" | "del" | "strike" | "strikethrough" => next.strike = true,
                    "u" | "ins" => next.underline = true,
                    "code" | "tt" | "kbd" | "samp" => next.mono = true,
                    "sup" => next.script = "sup",
                    "sub" => next.script = "sub",
                    "a" if a.values().any(|v| v == "note" || v.contains("noteref")) => {
                        next.script = "sup"
                    }
                    "h1" | "h2" | "h3" | "h4" | "epigraph" => next.kind = tag.clone(),
                    "h5" | "h6" | "subtitle" => next.kind = "h4".into(),
                    "title" if fb => {
                        next.kind = format!(
                            "h{}",
                            (1 + stack.iter().filter(|(k, _)| k == "section").count()).min(4)
                        )
                    }
                    "blockquote" | "dd" | "annotation" => next.kind = "quote".into(),
                    "cite" if fb => next.kind = "quote".into(),
                    "cite" => next.italic = true,
                    "pre" => {
                        next.kind = "quote".into();
                        next.mono = true;
                        next.pre = true;
                    }
                    "stanza" => next.kind = "verse".into(),
                    "center" | "figcaption" => next.kind = "center".into(),
                    "text-author" | "date" => {
                        next.kind = "right".into();
                        next.italic = true;
                    }
                    "td" | "th" => {
                        next.kind = "cell".into();
                        next.bold |= t == "th";
                    }
                    "ol" => {
                        next.number = Some(a.get("start").and_then(|s| s.parse().ok()).unwrap_or(1))
                    }
                    "ul" => next.number = None,
                    "li" if !next.skip => {
                        next.kind = format!(
                            "item{}",
                            stack
                                .iter()
                                .filter(|(k, _)| k == "ol" || k == "ul")
                                .count()
                                .clamp(1, 3)
                        );
                        kind = next.kind.clone();
                        if let Some((_, list)) =
                            stack.iter_mut().rev().find(|(k, _)| k == "ol" || k == "ul")
                            && let Some(n) = &mut list.number
                        {
                            *n = a.get("value").and_then(|s| s.parse().ok()).unwrap_or(*n);
                            line.push_str(&format!("{n}.&nbsp;&nbsp;"));
                            *n = n.saturating_add(1);
                        } else {
                            line.push_str("•&nbsp;&nbsp;");
                        }
                        mark = line.len();
                        spaced = true;
                    }
                    "hr" if !next.skip => content.push_str(r#"<p class="center">*   *   *</p>"#),
                    "br" if !next.skip => {
                        line.push_str("<br/>");
                        spaced = true;
                    }
                    _ => {}
                }
                if !part.ends_with("/>")
                    && !matches!(
                        t,
                        "br" | "hr"
                            | "img"
                            | "meta"
                            | "link"
                            | "input"
                            | "col"
                            | "area"
                            | "base"
                            | "embed"
                            | "source"
                            | "track"
                            | "wbr"
                            | "empty-line"
                    )
                {
                    if stack.len() > 512 {
                        bail!("Document nesting too deep")
                    }
                    stack.push((tag, next));
                }
            }
        }
        ensure!(
            readable || !pictures.is_empty(),
            "No readable text was found inside this file."
        );
        let mut thumb = None;
        if let Ok(reader) = image::ImageReader::new(Cursor::new(&cover)).with_guessed_format()
            && let Ok((w, h)) = reader.into_dimensions()
            && w.min(h) > 40
            && u64::from(w) * u64::from(h) <= 64_000_000
            && let Ok(face) = image::load_from_memory(&cover)
        {
            let mut buf = Cursor::new(vec![]);
            face.thumbnail(480, 720)
                .write_to(&mut buf, image::ImageFormat::Png)?;
            thumb = Some(buf.into_inner());
        }
        let title = names
            .iter()
            .map(|s| decode(&plain(s)).into_owned())
            .find(|s| !s.is_empty())
            .unwrap_or_else(|| fallback.to_owned());
        let author = authors
            .iter()
            .map(|s| decode(&plain(s)).into_owned())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        Ok(Self {
            title,
            author,
            cover: thumb,
            content,
            pictures,
        })
    }
}
