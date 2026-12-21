use super::*;
use crate::import::Publication;
use rusqlite::Connection;
use std::io::{Cursor, Write};
use tempfile::tempdir;
use zip::{ZipWriter, write::SimpleFileOptions};

const STORY: &str = "<FictionBook><description><title-info><author><first-name>Анна</first-name><last-name>Рид</last-name></author><book-title>Quiet Garden</book-title></title-info></description><body><section><title><p>Chapter One</p></title><p>First &amp; <emphasis>last</emphasis>.</p></section></body></FictionBook>";

#[test]
fn launch_keeps_background_and_shadow_layers_stable() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("sample.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    lib.import(&path).unwrap();
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Display", "Strong", "SemiBold", "Medium", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    for t in [0.01, 0.12, 0.24, 0.36, 0.48, 0.86, Entrance::DURATION] {
        app.launch = t;
        let output = ctx.run(RawInput::default(), |ctx| app.update(ctx, &mut frame));
        assert_eq!(
            app.clear_color(&Visuals::light()),
            WARM.to_normalized_gamma_f32()
        );
        let mut shadows = Vec::new();
        for shape in output.shapes {
            if let Shape::Rect(rect) = shape.shape
                && rect.rect.height() > rect.rect.width()
                && rect.rect.width() >= 112.
                && (7..=22).contains(&rect.corner_radius.nw)
            {
                shadows.push(rect.fill);
            }
        }
        assert_eq!(
            shadows,
            [1, 1, 1, 1, 1, 1, 2, 2, 2, 3, 3, 4, 4, 5, 5, 6].map(Color32::from_black_alpha)
        );
    }
}

#[test]
fn launch_staggers_covers_then_titles_and_settles_even_on_large_shelves() {
    let first = Entrance::new(0.12, 0);
    assert!(first.cover > 0. && first.label == 0.);
    assert_eq!(Entrance::new(0.12, 5).cover, 0.);
    let middle = Entrance::new(0.45, 0);
    assert!(middle.offset < first.offset && middle.offset > 0.);
    assert!(middle.label > 0. && middle.label < middle.cover);
    assert!(Entrance::new(0.45, 1).offset > middle.offset);
    for index in [0, 5, 12, usize::MAX] {
        let end = Entrance::new(Entrance::DURATION, index);
        assert_eq!((end.offset, end.cover, end.label), (0., 1., 1.));
    }
}

#[test]
fn launch_settles_at_one_second() {
    assert!(Entrance::new(0.999, 12).offset > 0.);
    assert_eq!(Entrance::new(1., 12).offset, 0.);
    assert_eq!(Entrance::DURATION, 1.);
}

#[test]
fn fb2_metadata_encodings_and_format() {
    for enc in ["windows-1251", "koi8-r", "utf-8"] {
        let source = format!("<?xml version='1.0' encoding='{enc}'?>{STORY}");
        let (bytes, _, failed) = encoding_rs::Encoding::for_label(enc.as_bytes())
            .unwrap()
            .encode(&source);
        assert!(!failed);
        let p = Publication::new(&bytes, "fallback").unwrap();
        assert_eq!(p.title, "Quiet Garden");
        assert_eq!(p.author, "Анна Рид");
        assert_eq!(
            p.content,
            "<p class=\"h2\">Chapter One</p><p>First &amp; <i>last</i>.</p>"
        );
    }
    let bytes: Vec<u8> = std::iter::once(0xfeffu16)
        .chain(STORY.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(Publication::new(&bytes, "").unwrap().author, "Анна Рид");
}

#[test]
fn epub_spine_images_lists_and_css() {
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    for (file, text) in [
        (
            "META-INF/container.xml",
            "<container><rootfile full-path='B/one.opf'/></container>",
        ),
        (
            "B/one.opf",
            "<package><dc:title>In Order</dc:title><dc:creator>Anna</dc:creator><manifest><item id='a' href='first.xhtml'/><item id='b' href='part%202.xhtml'/><item id='cover' media-type='image/png' href='img.png'/></manifest><spine><itemref idref='b'/><itemref idref='a'/></spine></package>",
        ),
        (
            "B/first.xhtml",
            "<body><table><tr><td>cell</td></tr></table><img src='img.png'/></body>",
        ),
        (
            "B/part 2.xhtml",
            "<html><head><link href='one.css'/></head><body><p class='middle'>First</p><ol><li>Dig</li><li>Plant</li></ol><script>ignored</script></body></html>",
        ),
        ("B/one.css", ".middle {text-align:center}"),
    ] {
        zip.start_file(file, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.start_file("B/img.png", SimpleFileOptions::default())
        .unwrap();
    let mut image = Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(600, 900)
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    zip.write_all(image.get_ref()).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let p = Publication::new(&bytes, "").unwrap();
    assert_eq!((p.title.as_str(), p.author.as_str()), ("In Order", "Anna"));
    assert!(p.content.starts_with("<p class=\"center\">First"));
    assert!(p.content.contains("2.&nbsp;&nbsp;Plant"));
    assert!(!p.content.contains("ignored"));
    assert_eq!(p.pictures, vec![image.into_inner()]);
    assert_eq!(
        image::load_from_memory(&p.cover.unwrap()).unwrap().width(),
        480
    );
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.epub");
    fs::write(&path, bytes).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    lib.import(&path).unwrap();
    drop(lib);
    fs::remove_file(root.path().join("library.db")).unwrap();
    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(
        lib.db
            .query_row("SELECT data FROM pictures", [], |r| r.get::<_, Vec<u8>>(0))
            .unwrap(),
        p.pictures[0]
    );
}

#[test]
fn copy_restart_rebuild_rename_delete() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let other = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    assert_eq!(id, lib.import(&path).unwrap());
    assert_eq!(lib.books.len(), 1);
    assert_eq!(
        lib.books[0].file.as_ref().unwrap().file_name().unwrap(),
        "QuietGarden.fb2"
    );
    lib.update(id, Change::Open).unwrap();
    lib.update(id, Change::Position(12, -4.5, 0.35)).unwrap();
    lib.update(id, Change::Rename("New Book")).unwrap();
    assert_eq!(lib.books[0].id, id);
    assert!(
        lib.books[0]
            .dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("NewBook-")
    );
    let file = lib.books[0].file.clone().unwrap();
    assert_eq!(file.file_name().unwrap(), "NewBook.fb2");
    let copy = Library::open(home.path(), other.path(), Some(&lib), false).unwrap();
    assert_eq!(copy.books[0].progress, Some(0.35));
    drop(copy);
    fs::remove_file(other.path().join("library.db")).unwrap();
    let mut copy = Library::open(home.path(), other.path(), None, true).unwrap();
    let book = &copy.books[0];
    assert_eq!(book.title, "New Book");
    assert_eq!(
        copy.db
            .query_row("SELECT anchor,shift FROM books", [], |r| Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, f64>(1)?
            )))
            .unwrap(),
        (12, -4.5)
    );
    let extra = book.dir.join("personal.txt");
    fs::write(&extra, "unrelated").unwrap();
    let original = book.file.clone().unwrap();
    let meta = book.dir.join("metadata.db");
    copy.remove(book.id).unwrap();
    assert!(extra.exists() && !original.exists() && !meta.exists() && copy.books.is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), STORY);
    assert_eq!(fs::read_to_string(path).unwrap(), STORY);
}

#[test]
fn fallback_names_order_and_recovery() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let other = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY.replace("Quiet Garden", "CON")).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let file = lib.books[0].file.clone().unwrap();
    assert_eq!(file.file_stem().unwrap().len(), 8);
    lib.update(id, Change::Open).unwrap();
    fs::write(home.path().join("second.fb2"), STORY).unwrap();
    lib.import(&home.path().join("second.fb2")).unwrap();
    assert_eq!(lib.books[0].id, id);
    drop(lib);
    let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(lib.books[0].id, id);
    fs::remove_file(&file).unwrap();
    assert_eq!(lib.import(&path).unwrap(), id);
    assert!(file.exists());
    let copy = Library::open(home.path(), other.path(), Some(&lib), false).unwrap();
    assert_eq!(
        copy.books[0].file.as_ref().unwrap().file_name(),
        file.file_name()
    );
    drop(copy);
    let meta = lib.books[0].dir.join("metadata.db");
    fs::remove_file(&meta).unwrap();
    drop(lib);
    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert!(meta.exists());
    drop(lib);
    fs::write(root.path().join("library.db"), [1; 1000]).unwrap();
    assert_eq!(
        Library::open(home.path(), root.path(), None, true)
            .unwrap()
            .books
            .len(),
        2
    );
}

#[test]
fn reject_unsafe_actions_and_rollback() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let other = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let file = lib.books[0].file.clone().unwrap();
    fs::write(&file, "different").unwrap();
    assert!(lib.remove(id).is_err());
    assert_eq!(fs::read_to_string(file).unwrap(), "different");
    let meta = Connection::open(lib.books[0].dir.join("metadata.db")).unwrap();
    meta.execute("UPDATE books SET digest='bad'", []).unwrap();
    assert!(lib.update(id, Change::Rename("wrong")).is_err());
    assert_eq!(
        lib.db
            .query_row("SELECT title FROM books", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "Quiet Garden"
    );
    fs::write(other.path().join("other.txt"), "data").unwrap();
    assert!(Library::open(home.path(), other.path(), Some(&lib), false).is_err());
    assert_eq!(
        fs::read_to_string(home.path().join("library.txt")).unwrap(),
        root.path().to_str().unwrap()
    );
    assert!(Publication::new(b"PKbroken", "").is_err());
    assert!(Publication::new(b"<body></body>", "").is_err());
    assert!(lib.import(&other.path().join("other.txt")).is_err());
}

#[test]
fn appearance_and_position_survive_reflow() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(
        &path,
        STORY.replace(
            "First",
            &"<p>Hello garden 😀 beside the water αβ</p>".repeat(500),
        ),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let mut a = Appearance::default();
    let ctx = Context::default();
    ctx.set_fonts(FontDefinitions::default());
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    for key in [
        Key::PageDown,
        Key::ArrowDown,
        Key::Plus,
        Key::End,
        Key::Home,
    ] {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            ..Default::default()
        };
        input.events.push(Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                reader
                    .show(ui, &mut lib, &mut a, true, true, false)
                    .unwrap();
            });
        });
        reader.save(&mut lib).unwrap();
        let progress = lib.books[0].progress.unwrap();
        match key {
            Key::End => assert_eq!(progress, 1.),
            Key::Home => assert_eq!(progress, 0.),
            Key::Plus => assert_eq!(a.zoom, 105),
            _ => assert!(progress > 0. && progress < 0.1),
        }
    }
    a.ink = [1, 27, 89];
    a.paper = THEMES[2].1;
    a.margins = [11, 15];
    a.apply(&mut lib).unwrap();
    assert!(Appearance::new(&lib) == a);
}

#[test]
fn rename_collision_keeps_unrelated_file() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    fs::write(lib.books[0].dir.join("Other.fb2"), "leave alone").unwrap();
    assert!(lib.update(id, Change::Rename("Other")).is_err());
    assert_eq!(
        fs::read_to_string(lib.books[0].dir.join("Other.fb2")).unwrap(),
        "leave alone"
    );
    assert_eq!(
        fs::read_to_string(lib.books[0].file.as_ref().unwrap()).unwrap(),
        STORY
    );
}

#[test]
fn independent_libraries_and_metadata_only_copy() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let other = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    lib.import(&path).unwrap();
    let mut alt = Library::open(home.path(), other.path(), None, false).unwrap();
    fs::write(&path, STORY.replace("Quiet Garden", "Other")).unwrap();
    alt.import(&path).unwrap();
    drop(alt);
    let alt = Library::open(home.path(), other.path(), Some(&lib), false).unwrap();
    assert_eq!(alt.books.len(), 1);
    assert_eq!(alt.books[0].title, "Other");
    assert_eq!(lib.books[0].title, "Quiet Garden");
    let dir = lib.books[0].dir.clone();
    let raw = root.path().join(&lib.books[0].digest);
    drop(lib);
    fs::rename(&dir, &raw).unwrap();
    fs::rename(raw.join("QuietGarden.fb2"), raw.join("book.fb2")).unwrap();
    let restored = Library::open(home.path(), root.path(), Some(&alt), false).unwrap();
    assert_eq!(restored.books[0].dir, dir);
    assert!(dir.join("QuietGarden.fb2").is_file());
}
#[test]
fn wheel_zoom_selection_and_restart() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(
        &path,
        STORY.replace("First", &"<p>Garden text</p>".repeat(50)),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let mut a = Appearance::default();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut anchor = 0;
    for n in 0..5 {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            ..Default::default()
        };
        match n {
            0 => input.events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0., -1.),
                modifiers: Modifiers::NONE,
            }),
            1 | 2 => input.events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0., 0.5),
                modifiers: Modifiers::CTRL,
            }),
            3 => {
                input.events.push(Event::Key {
                    key: Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::CTRL,
                });
                input.events.push(Event::Copy);
            }
            _ => {
                reader = Reader::open(&mut lib, id).unwrap();
            }
        }
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                reader
                    .show(ui, &mut lib, &mut a, true, true, false)
                    .unwrap();
            });
        });
        reader.save(&mut lib).unwrap();
        let current = lib
            .db
            .query_row("SELECT anchor FROM books", [], |r| r.get::<_, i64>(0))
            .unwrap();
        if n == 0 {
            anchor = current;
            assert!(anchor > 0 && anchor < 100);
        }
        assert_eq!(current, anchor);
        assert_eq!(a.zoom, if n < 2 { 100 } else { 105 });
        if n == 3 {
            assert!(
                out.platform_output
                    .commands
                    .iter()
                    .any(|c| matches!(c,OutputCommand::CopyText(s) if s.contains("Garden text")))
            );
        }
    }
}

#[test]
fn inline_picture_and_drm() {
    use base64::Engine;
    let mut png = Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(24, 24)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(png.get_ref());
    let fb = format!(
        "<FictionBook><body><p>Before <image l:href='#a'/> after</p></body><binary id='a'>{encoded}</binary></FictionBook>"
    );
    let p = Publication::new(fb.as_bytes(), "").unwrap();
    assert!(p.content.contains("Before <img src=\"1\""));
    assert_eq!(p.pictures.len(), 1);
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    zip.start_file("META-INF/encryption.xml", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"<CipherReference URI='chapter.xhtml'/>")
        .unwrap();
    assert!(
        Publication::new(&zip.finish().unwrap().into_inner(), "")
            .err()
            .unwrap()
            .to_string()
            .contains("copy-protected")
    );
}

#[test]
fn motion_saves_after_rest_and_pages_by_paragraph() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let words = "quiet garden path river light stone morning window letter house walked slowly under old trees";
    let body = (0..120)
        .map(|n| format!("<p>{n} {}</p>", words.repeat(2 + n % 4)))
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let mut a = Appearance::default();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let content: String = lib
        .db
        .query_row("SELECT content FROM books", [], |r| r.get(0))
        .unwrap();
    let mut starts = vec![];
    let mut at = 0;
    let tags = regex::Regex::new("<[^>]*>").unwrap();
    for paragraph in content.split("</p>") {
        let Some(open) = paragraph.rfind("<p") else {
            continue;
        };
        let inner = &paragraph[open..];
        let text = inner[inner.find('>').unwrap() + 1..].to_owned();
        let plain = tags.replace_all(&text, "");
        starts.push(at);
        at += html_escape::decode_html_entities(&plain)
            .encode_utf16()
            .count()
            + 1;
    }
    let stored = |lib: &Library| {
        lib.db
            .query_row("SELECT anchor,shift FROM books", [], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))
            })
            .unwrap()
    };
    let mut frame = |reader: &mut Reader, lib: &mut Library, event: Option<Event>| {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(2048., 1104.))),
            focused: true,
            ..Default::default()
        };
        input.events.extend(event);
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                reader.show(ui, lib, &mut a, true, true, false).unwrap();
            });
        });
        std::thread::sleep(Duration::from_millis(10));
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t)
                    if t.pos.y >= s.clip_rect.top() && t.pos.y < s.clip_rect.bottom() =>
                {
                    t.galley
                        .text()
                        .split_whitespace()
                        .next()?
                        .parse::<usize>()
                        .ok()
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    frame(&mut reader, &mut lib, None);
    let initial = stored(&lib);
    frame(
        &mut reader,
        &mut lib,
        Some(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., -1.),
            modifiers: Modifiers::NONE,
        }),
    );
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(250) {
        frame(&mut reader, &mut lib, None);
        assert_eq!(stored(&lib), initial);
    }
    while stored(&lib) == initial && began.elapsed() < Duration::from_secs(4) {
        frame(&mut reader, &mut lib, None);
    }
    let (anchor, shift) = stored(&lib);
    assert!(anchor > 0);
    assert_eq!(shift, -5.);
    for key in [Key::PageDown, Key::PageDown, Key::PageDown, Key::PageUp] {
        let previous = frame(&mut reader, &mut lib, None);
        let before = stored(&lib);
        frame(
            &mut reader,
            &mut lib,
            Some(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }),
        );
        let began = Instant::now();
        while stored(&lib) == before && began.elapsed() < Duration::from_secs(4) {
            frame(&mut reader, &mut lib, None);
        }
        let (anchor, shift) = stored(&lib);
        let current = frame(&mut reader, &mut lib, None);
        assert!(!current.is_empty());
        if key == Key::PageDown {
            assert!(anchor > before.0);
            assert!(starts.contains(&(anchor as usize)), "{anchor} {starts:?}");
            assert_eq!(previous.last(), current.first());
        } else {
            assert!(anchor < before.0);
            assert_eq!(previous.first(), current.last());
        }
        assert_eq!(shift, -5.);
    }
}

#[test]
fn interface_weights_and_kerning_match_qt() {
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for (key, bytes) in [
        (
            "Inter",
            include_bytes!(concat!(env!("OUT_DIR"), "/Inter-400.ttf")).as_slice(),
        ),
        (
            "Medium",
            include_bytes!(concat!(env!("OUT_DIR"), "/Inter-500.ttf")).as_slice(),
        ),
        (
            "SemiBold",
            include_bytes!(concat!(env!("OUT_DIR"), "/Inter-600.ttf")).as_slice(),
        ),
        (
            "Strong",
            include_bytes!(concat!(env!("OUT_DIR"), "/Inter-700.ttf")).as_slice(),
        ),
        (
            "Display",
            include_bytes!(concat!(env!("OUT_DIR"), "/InterDisplay-700.ttf")).as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(key.into(), FontData::from_static(bytes).into());
        fonts
            .families
            .insert(FontFamily::Name(key.into()), vec![key.into()]);
    }
    ctx.set_fonts(fonts);
    ctx.set_pixels_per_point(8.);
    let _ = ctx.run(RawInput::default(), |_| {});
    for (text, family, size, qt) in [
        ("Library", "Display", 34., 111.046_875),
        ("AVATAR Wave Tolkien", "Inter", 20., 205.690_63),
        ("AVATAR Wave Tolkien", "Medium", 20., 208.815_63),
        ("AVATAR Wave Tolkien", "SemiBold", 20., 211.868_75),
        ("AVATAR Wave Tolkien", "Strong", 20., 214.956_25),
    ] {
        let width = ctx.fonts(|f| {
            f.layout_no_wrap(
                text.into(),
                FontId::new(size, FontFamily::Name(family.into())),
                Color32::WHITE,
            )
            .size()
            .x
        });
        assert!(
            (width - qt).abs() <= 1.,
            "{text} {family} {size}: {width} vs Qt {qt}"
        );
    }
}

#[test]
fn dictionary_sources() {
    use crate::dictionary::Dictionary;
    let pre = Dictionary::lookup("the", |_| panic!());
    assert_eq!(pre["entries"][0]["partOfSpeech"], "definite article");
    let hit = Dictionary::lookup("testword", |fallback| {
        assert!(!fallback);
        Ok(r#"<div class="pr dictionary" data-id="cacd"><span class="pos dpos">noun</span><div class="def ddef_d db">a <b>cat</b> &amp; dog:</div><div class="examp dexamp">First.</div><div class="examp dexamp">Second.</div><div class="pr dictionary"><div class="def ddef_d db">wrong</div>"#.into())
    });
    assert_eq!(
        hit["entries"],
        serde_json::json!([{"partOfSpeech":"noun","definition":"a cat & dog","example":"First."}])
    );
    let alt = Dictionary::lookup("testword", |fallback| {
        if fallback {
            Ok(serde_json::json!([{"word":"Testword","meanings":[{"partOfSpeech":"noun","definitions":vec![serde_json::json!({"definition":"other:","example":"hi"});8]}]}]).to_string())
        } else {
            Ok("no American section".into())
        }
    });
    assert_eq!(alt["source"], "wiktionary");
    assert_eq!(alt["word"], "Testword");
    assert_eq!(alt["entries"].as_array().unwrap().len(), 6);
    assert_eq!(alt["entries"][0]["definition"], "other");
    assert_eq!(
        Dictionary::lookup("testword", |_| Err("Word not found".into()))["reason"],
        "Word not found"
    );
}

#[test]
fn dictionary_reader_hover() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(
        &path,
        STORY.replace(
            "Chapter One",
            "The world the</p><p>café жword тест cafe\u{301} can't",
        ),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let animate = std::cell::Cell::new(true);
    let time = std::cell::Cell::new(0.0);
    let frame = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
                time: Some(time.get()),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    reader
                        .show(
                            ui,
                            lib,
                            &mut Appearance::default(),
                            true,
                            animate.get(),
                            false,
                        )
                        .unwrap();
                });
            },
        )
    };
    let out = frame(&mut reader, &mut lib, vec![]);
    let (point, second, third) = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with("The") => {
                let row = &t.galley.rows[0];
                let left = t.pos + vec2(0., row.size.y / 2.);
                Some((
                    left + vec2(12., 0.),
                    left + vec2(row.x_offset(6), 0.),
                    left + vec2(row.x_offset(11), 0.),
                ))
            }
            _ => None,
        })
        .unwrap();
    let (left, row) = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with("café") => {
                let row = &t.galley.rows[0];
                Some((t.pos + vec2(0., row.size.y / 2.), row))
            }
            _ => None,
        })
        .unwrap();
    for i in [1, 8, 13, 18, 24] {
        let pt = left + vec2(row.x_offset(i), 0.);
        frame(&mut reader, &mut lib, vec![Event::PointerMoved(pt)]);
        if i == 24 {
            assert_eq!(reader.dictionary.word, "can't");
        } else {
            assert!(
                reader.dictionary.word.is_empty(),
                "{}",
                reader.dictionary.word
            );
            assert!(reader.dictionary.deadline.is_none());
        }
    }
    reader.dictionary.deadline = None;
    reader.dictionary.word = "part".into();
    reader
        .dictionary
        .show(&ctx, Rect::from_min_size(Pos2::ZERO, vec2(900., 700.)), 100);
    let data = reader.dictionary.result.as_ref().unwrap();
    assert!(data["entries"].as_array().unwrap().len() > 2);
    let definitions: Vec<_> = reader
        .dictionary
        .card
        .iter()
        .filter_map(|s| match s {
            Shape::Text(t)
                if data["entries"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|entry| entry["definition"] == t.galley.text()) =>
            {
                Some(t.galley.text())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        definitions,
        [
            data["entries"][0]["definition"].as_str().unwrap(),
            data["entries"][1]["definition"].as_str().unwrap()
        ]
    );
    reader.dictionary = crate::dictionary::Dictionary {
        enabled: true,
        ..Default::default()
    };
    frame(&mut reader, &mut lib, vec![Event::PointerMoved(point)]);
    assert_eq!(reader.dictionary.word, "The");
    assert!(reader.dictionary.result.is_none());
    assert!(
        reader
            .dictionary
            .deadline
            .unwrap()
            .saturating_duration_since(Instant::now())
            > Duration::from_millis(250)
    );
    reader.dictionary.deadline = Some(Instant::now());
    frame(&mut reader, &mut lib, vec![]);
    assert_eq!(reader.dictionary.word, "The");
    let card = |out: FullOutput| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Rect(r) if r.corner_radius.nw == 12 && r.stroke.width == 1. => {
                    Some((r.fill.a(), r.rect))
                }
                _ => None,
            })
            .unwrap_or((0, Rect::from_center_size(point, Vec2::ZERO)))
    };
    let mut bounds = Rect::from_center_size(point, Vec2::ZERO);
    let mut partial = bounds;
    let mut previous = 0;
    for tick in 1..=54 {
        time.set(tick as f64 / 180.);
        let (current, rect) = card(frame(&mut reader, &mut lib, vec![]));
        assert!(rect.width() >= bounds.width() && rect.height() >= bounds.height());
        if tick == 12 {
            assert!(rect.width() > 0. && rect.width() < 300.);
            partial = rect;
        }
        bounds = rect;
        assert!(current >= previous && current - previous <= 10);
        previous = current;
    }
    assert_eq!(bounds.width(), 420.);
    let fraction = partial.width() / bounds.width();
    assert!(partial.min.distance(point.lerp(bounds.min, fraction)) < 0.01);
    assert!(partial.max.distance(point.lerp(bounds.max, fraction)) < 0.01);
    assert_eq!(previous, 255);
    assert_eq!(reader.dictionary.result.as_ref().unwrap()["word"], "the");
    frame(
        &mut reader,
        &mut lib,
        vec![Event::PointerMoved(point + vec2(2., 0.))],
    );
    assert_eq!(reader.dictionary.progress, 1.);
    for (at, name, start) in [(third, "the", 0.3), (second, "world", 0.36)] {
        time.set(start);
        let (_, initial) = card(frame(&mut reader, &mut lib, vec![Event::PointerMoved(at)]));
        assert_eq!(initial, bounds);
        assert_eq!(reader.dictionary.word.to_lowercase(), name);
        assert_eq!(reader.dictionary.anchor, at);
        assert!(reader.dictionary.deadline.is_some());
        assert!(reader.dictionary.result.is_none());
        time.set(start + 0.06);
        let loading = frame(&mut reader, &mut lib, vec![]);
        assert!(
            loading
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text()=="loading…"))
        );
        let (opacity, moved) = card(loading);
        assert_eq!(opacity, 255);
        assert_ne!(moved, initial);
        bounds = moved;
    }
    time.set(0.65);
    let (_, loading) = card(frame(&mut reader, &mut lib, vec![]));
    reader.dictionary.deadline = Some(Instant::now());
    assert_eq!(card(frame(&mut reader, &mut lib, vec![])).1, loading);
    assert_eq!(reader.dictionary.result.as_ref().unwrap()["word"], "world");
    time.set(0.73);
    let (_, growing) = card(frame(&mut reader, &mut lib, vec![]));
    assert!(growing.height() > loading.height());
    time.set(1.4);
    (previous, bounds) = card(frame(&mut reader, &mut lib, vec![]));
    assert_eq!(previous, 255);
    let key = |key, alt| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            alt,
            ..Default::default()
        },
    };
    frame(&mut reader, &mut lib, vec![key(Key::Escape, false)]);
    for tick in 1..=45 {
        time.set(1.4 + tick as f64 / 180.);
        let (current, rect) = card(frame(&mut reader, &mut lib, vec![]));
        assert!(rect.width() <= bounds.width() && rect.height() <= bounds.height());
        if tick == 26 {
            assert!(rect.width() > 0. && rect.width() < 300.);
        }
        bounds = rect;
        assert!(current <= previous && previous - current <= 11);
        previous = current;
    }
    assert_eq!(previous, 0);
    assert!(reader.dictionary.word.is_empty());
    frame(
        &mut reader,
        &mut lib,
        vec![Event::PointerMoved(pos2(4., point.y))],
    );
    reader.dictionary.deadline = Some(Instant::now());
    frame(&mut reader, &mut lib, vec![]);
    assert!(reader.dictionary.word.is_empty());
    frame(&mut reader, &mut lib, vec![Event::PointerMoved(point)]);
    reader.dictionary.deadline = Some(Instant::now());
    animate.set(false);
    let popup = frame(&mut reader, &mut lib, vec![]);
    assert!(
        popup
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="AMERICAN"))
    );
    frame(
        &mut reader,
        &mut lib,
        vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., -1.),
            modifiers: Modifiers::default(),
        }],
    );
    assert!(reader.dictionary.word.is_empty());
    frame(&mut reader, &mut lib, vec![key(Key::X, true)]);
    assert!(!Reader::open(&mut lib, id).unwrap().dictionary.enabled);
}

#[test]
fn reading_column_uses_space_beside_progress() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    for (width, bottom) in [(2048., 1096.), (900., 1048.)] {
        let out = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 1104.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    reader
                        .show(ui, &mut lib, &mut Appearance::default(), true, false, false)
                        .unwrap();
                });
            },
        );
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains("Chapter One") && s.clip_rect.bottom() == bottom)));
    }
}

#[test]
fn update_check_fetches_on_consecutive_launches_and_keeps_offline_result() {
    let home = tempdir().unwrap();
    let home = home.path();
    let new = Version::new(999, 10, 0);
    let found = UpdateCheck::check(home, || {
        Some(r#"{"tag_name":"v999.10.0","draft":false,"prerelease":false}"#.into())
    });
    assert_eq!(found.available.as_ref(), Some(&new));
    let restarted = UpdateCheck::check(home, || {
        Some(r#"{"tag_name":"v999.11.0","draft":false,"prerelease":false}"#.into())
    });
    assert_eq!(restarted.available, Some(Version::new(999, 11, 0)));
    let offline = UpdateCheck::check(home, || None);
    assert!(offline.failed);
    assert_eq!(offline.available, restarted.available);
    let current = UpdateCheck::check(home, || {
        Some(
            serde_json::json!({"tag_name":format!("v{VERSION}"),"draft":false,"prerelease":false})
                .to_string(),
        )
    });
    assert!(!current.failed && current.available.is_none());
    let renewed = UpdateCheck::check(home, || {
        Some(r#"{"tag_name":"v999.10.0","draft":false,"prerelease":false}"#.into())
    });
    assert_eq!(renewed.available, Some(new));
}

#[test]
fn update_check_starts_once_even_before_folder_selection() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let mut app = App::new(
        home.path().into(),
        None,
        Appearance::default(),
        Dialog::Folder,
        String::new(),
    );
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Display", "Strong", "SemiBold", "Medium", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let _ = ctx.run(RawInput::default(), |ctx| app.update(ctx, &mut frame));
    assert!(app.checking.is_some() || app.updates.is_some());
    let (tx, rx) = mpsc::channel();
    app.checking = Some((rx, false));
    tx.send(UpdateCheck {
        available: None,
        failed: true,
    })
    .unwrap();
    for _ in 0..3 {
        let _ = ctx.run(RawInput::default(), |ctx| app.update(ctx, &mut frame));
        assert!(app.checking.is_none() && app.updates.as_ref().is_some_and(|u| u.failed));
        assert!(app.update_notice.is_none());
    }
}

#[test]
fn update_check_rejects_unstable_malformed_and_older_releases() {
    let home = tempdir().unwrap();
    for body in [
        r#"{"tag_name":"v999.0.0","draft":true,"prerelease":false}"#,
        r#"{"tag_name":"v999.0.0","draft":false,"prerelease":true}"#,
        r#"{"tag_name":"v999.0.0-rc.1","draft":false,"prerelease":false}"#,
        r#"{"tag_name":"v999.0.0/other","draft":false,"prerelease":false}"#,
        r#"{"tag_name":"v999.0.0"}"#,
        "offline",
    ] {
        let check = UpdateCheck::check(home.path(), || Some(body.into()));
        assert!(check.failed && check.available.is_none(), "{body}");
    }
    let old = UpdateCheck::check(home.path(), || {
        Some(r#"{"tag_name":"v0.0.1","draft":false,"prerelease":false}"#.into())
    });
    assert!(!old.failed && old.available.is_none());
}

#[test]
fn update_signature_binds_package_version_and_key() {
    use ed25519_dalek::{Signer, SigningKey, VerifyingKey, pkcs8::DecodePublicKey};
    use sha2::{Digest, Sha256};
    use update::SignedRelease;
    let signer = SigningKey::from_bytes(&[7; 32]);
    let key = signer.verifying_key();
    let public = VerifyingKey::from_public_key_pem(include_str!("release-public.pem")).unwrap();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let (name, binary) = if cfg!(target_os = "linux") {
        (
            "HoverLibrary/HoverLibrary",
            b"\x7fELF\x02\x01trial".as_slice(),
        )
    } else {
        ("HoverLibrary/HoverLibrary.exe", b"MZtrial".as_slice())
    };
    zip.start_file(name, SimpleFileOptions::default()).unwrap();
    zip.write_all(binary).unwrap();
    let mut data = zip.finish().unwrap().into_inner();
    let version = Version::new(999, 0, 0);
    let (package, other) = if cfg!(target_os = "macos") {
        ("HoverLibrary-macOS.zip", "HoverLibrary-Portable.zip")
    } else if cfg!(target_os = "linux") {
        ("HoverLibrary-Linux-x86_64.zip", "HoverLibrary-Portable.zip")
    } else {
        ("HoverLibrary-Portable.zip", "HoverLibrary-macOS.zip")
    };
    let message = format!("{package}\nv999.0.0\n{:x}\n", Sha256::digest(&data));
    let sig = signer.sign(message.as_bytes()).to_bytes();
    let signed = SignedRelease::new(&version, data.clone(), &sig, &key).unwrap();
    #[cfg(not(target_os = "macos"))]
    assert_eq!(signed.0, binary);
    #[cfg(target_os = "macos")]
    assert!(update::MacUpdate::new(tempdir().unwrap().path(), signed).is_err());
    let wrong = signer
        .sign(message.replace(package, other).as_bytes())
        .to_bytes();
    assert!(SignedRelease::new(&version, data.clone(), &wrong, &key).is_err());
    assert!(SignedRelease::new(&version, data.clone(), &sig, &public).is_err());
    assert!(SignedRelease::new(&Version::new(999, 0, 1), data.clone(), &sig, &key).is_err());
    assert!(SignedRelease::new(&version, data.clone(), &[], &key).is_err());
    data.push(0);
    assert!(SignedRelease::new(&version, data, &sig, &key).is_err());
}

#[test]
fn update_controls_fit_library_and_report_manual_status() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Display", "Strong", "SemiBold", "Medium", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    app.launch = Entrance::DURATION;
    app.updates = Some(UpdateCheck {
        available: Some(Version::new(999, 0, 0)),
        failed: false,
    });
    for width in [560., 1020., 1079., 1080., 1180.] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 500.))),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        let labels: HashMap<_, _> = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Text(t) => {
                    Some((t.galley.text(), Rect::from_min_size(t.pos, t.galley.size())))
                }
                _ => None,
            })
            .collect();
        let version = labels[concat!("v", env!("CARGO_PKG_VERSION"))];
        let check = labels["Check for updates"];
        let install = labels["Update and restart"];
        assert!(version.left() >= 0. && version.right() < install.left());
        assert!(install.right() < check.left() && check.right() < width);
        assert!(!install.intersects(labels["Library Folder…"]));
        assert!(!version.intersects(labels["Library"]));
        if version.center().y < 85. {
            assert!(version.left() > labels["Library"].right() + 152.);
        }
        assert!(labels.contains_key("v999.0.0 available"));
    }
    let (tx, rx) = mpsc::channel();
    app.checking = Some((rx, true));
    tx.send(UpdateCheck {
        available: None,
        failed: false,
    })
    .unwrap();
    let out = ctx.run(RawInput::default(), |ctx| app.update(ctx, &mut frame));
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text()=="Up to date"))
    );
    assert!(
        !out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text()=="Update and restart"))
    );
}

#[test]
fn application_identity() {
    assert_eq!(APP_NAME, "HoverLibrary");
    assert_eq!(env!("CARGO_PKG_NAME"), "hoverlibrary");
}

#[test]
fn macos_bundle_stages_only_required_files_and_cleans_up() {
    use update::{MacUpdate, SignedRelease};
    let dir = tempdir().unwrap();
    let root = dir.path();
    for complete in [false, true] {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for name in [
            "Info.plist",
            "MacOS/HoverLibrary",
            "Resources/HoverLibrary.icns",
            "Resources/Inter-OFL.txt",
            "Resources/OpenSans-OFL.txt",
            "Resources/unrelated",
            "_CodeSignature/CodeResources",
        ] {
            if !complete && name == "MacOS/HoverLibrary" {
                continue;
            }
            zip.start_file(
                format!("HoverLibrary.app/Contents/{name}"),
                SimpleFileOptions::default(),
            )
            .unwrap();
            zip.write_all(name.as_bytes()).unwrap();
        }
        let release = SignedRelease(zip.finish().unwrap().into_inner());
        let result = MacUpdate::new(root, release);
        if complete {
            let update = result.unwrap();
            assert!(update.bundle.starts_with(update.stage.path()));
            let contents = update.bundle.join("Contents");
            assert_eq!(
                fs::read(contents.join("MacOS/HoverLibrary")).unwrap(),
                b"MacOS/HoverLibrary"
            );
            assert!(contents.join("_CodeSignature/CodeResources").is_file());
            assert!(!contents.join("Resources/unrelated").exists());
        } else {
            assert!(result.is_err());
        }
        assert_eq!(fs::read_dir(root).unwrap().count(), 0);
    }
    #[cfg(target_os = "macos")]
    if let Some(zip) = std::env::var_os("HOVERLIBRARY_MACOS_PACKAGE") {
        let update = MacUpdate::new(root, SignedRelease(fs::read(zip).unwrap())).unwrap();
        assert!(
            std::process::Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict", "--all-architectures"])
                .arg(&update.bundle)
                .status()
                .unwrap()
                .success()
        );
    }
}

#[test]
fn macos_finder_metadata_allows_copy_and_preserves_unrelated_files() {
    let home = tempdir().unwrap();
    let source = tempdir().unwrap();
    let dest = tempdir().unwrap();
    let path = home.path().join("sample.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), source.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(id, Change::Position(11, -2.25, 0.375)).unwrap();
    let finder = dest.path().join(".DS_Store");
    fs::write(&finder, b"finder").unwrap();
    let copied = Library::open(home.path(), dest.path(), Some(&lib), false).unwrap();
    assert_eq!(copied.books[0].progress, Some(0.375));
    assert_eq!(
        fs::read_to_string(copied.books[0].file.as_ref().unwrap()).unwrap(),
        STORY
    );
    assert_eq!(fs::read(finder).unwrap(), b"finder");
    let other = tempdir().unwrap();
    fs::create_dir(other.path().join(".DS_Store")).unwrap();
    assert!(Library::open(home.path(), other.path(), Some(&lib), false).is_err());
}

#[cfg(unix)]
#[test]
fn unix_rejects_links_and_handles_long_unicode_names() {
    use std::os::unix::fs::symlink;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let linked = home.path().join("linked");
    symlink(root.path(), &linked).unwrap();
    assert!(Library::open(home.path(), &linked, None, false).is_err());
    let index = root.path().join("library.db");
    let outside = home.path().join("outside");
    symlink(&outside, &index).unwrap();
    assert!(Library::open(home.path(), root.path(), None, false).is_err());
    assert!(!outside.exists());
    fs::remove_file(index).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let file = home.path().join("original.fb2");
    fs::write(&file, STORY.replace("Quiet Garden", &"書".repeat(110))).unwrap();
    let id = lib.import(&file).unwrap();
    let copy = lib.books[0].file.clone().unwrap();
    assert_eq!(copy.file_stem().unwrap().len(), 8);
    drop(lib);
    let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(lib.books[0].file.as_ref(), Some(&copy));
    fs::remove_file(&copy).unwrap();
    symlink(&file, &copy).unwrap();
    assert!(lib.remove(id).is_err());
    assert!(file.exists());
    fs::remove_file(&copy).unwrap();
    fs::copy(&file, &copy).unwrap();
    lib.update(id, Change::Rename("Test")).unwrap();
    let collision = lib.books[0].dir.join("test.fb2");
    if !collision.exists() {
        fs::write(&collision, "unrelated").unwrap();
        assert!(lib.update(id, Change::Rename("test")).is_err());
        assert_eq!(
            fs::read_to_string(lib.books[0].dir.join("test.fb2")).unwrap(),
            "unrelated"
        );
    } else {
        lib.update(id, Change::Rename("test")).unwrap();
        assert_eq!(
            fs::read(&file).unwrap(),
            fs::read(lib.books[0].file.as_ref().unwrap()).unwrap()
        );
    }
}

#[test]
fn macos_reader_accepts_command_and_control_with_trackpad_and_keys() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let path = home.path().join("sample.fb2");
    fs::write(
        &path,
        STORY.replace("First", &"<p>Garden text</p>".repeat(45)),
    )
    .unwrap();
    let book = lib.import(&path).unwrap();
    let reader = Reader::open(&mut lib, book).unwrap();
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    app.reader = Some(reader);
    app.updates = Some(UpdateCheck {
        available: None,
        failed: false,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Inter",
        "Strong",
        "SemiBold",
        "Medium",
        "Bold",
        "Regular",
        "Italic",
        "BoldItalic",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    for modifiers in [Modifiers::MAC_CMD | Modifiers::COMMAND, Modifiers::CTRL] {
        for key in [
            None,
            Some(Key::A),
            Some(Key::Num0),
            Some(Key::Comma),
            Some(Key::Escape),
        ] {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                modifiers,
                focused: true,
                ..Default::default()
            };
            if let Some(key) = key {
                input.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                });
                if key == Key::A {
                    input.events.push(if modifiers.ctrl {
                        Event::Key {
                            key: Key::C,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers,
                        }
                    } else {
                        Event::Copy
                    });
                }
            } else {
                input.events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0., 40.),
                    modifiers,
                });
            }
            let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
            match key {
                None => assert_eq!(app.look.zoom, 105),
                Some(Key::A) => {
                    assert!(out.platform_output.commands.iter().any(
                        |c| matches!(c,OutputCommand::CopyText(t) if t.contains("Garden text"))
                    ))
                }
                Some(Key::Num0) => assert_eq!(app.look.zoom, 100),
                Some(Key::Comma) => assert!(app.reader.as_ref().unwrap().panel),
                _ => assert!(!app.reader.as_ref().unwrap().panel),
            }
        }
    }
}

#[test]
fn macos_titlebar_works_without_windows_fonts() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    app.launch = Entrance::DURATION;
    app.updates = Some(UpdateCheck {
        available: None,
        failed: false,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Display", "Strong", "SemiBold", "Medium"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    for (index, expected) in [
        ViewportCommand::Minimized(true),
        ViewportCommand::Maximized(true),
        ViewportCommand::Close,
    ]
    .into_iter()
    .enumerate()
    {
        let pos = pos2(1180. - 115. + 46. * index as f32, 16.);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            ..Default::default()
        };
        input.events.push(Event::PointerMoved(pos));
        for pressed in [true, false] {
            input.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        let result = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        assert!(
            result.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&expected)
        );
        assert!(result.shapes.iter().any(|s| matches!(&s.shape, Shape::LineSegment {points, ..} if points[0].x > 1140. && points[0].y < 24.)));
    }
}

#[test]
fn garden_grows_once_per_local_day_without_decay() {
    let dir = tempdir().unwrap();
    let home = dir.path();
    let first = Garden::new(home, 20261231);
    assert!(first.growing);
    assert_eq!(first.days, 1);
    let again = Garden::new(home, 20261231);
    assert!(!again.growing);
    assert_eq!(again.days, 1);
    let later = Garden::new(home, 20270210);
    assert!(later.growing);
    assert_eq!(later.days, 2);
    assert_eq!(Garden::new(home, 20270101).days, 2);
    assert_eq!(Garden::new(home, 20270210).days, 2);
}
