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
fn offline_hover_asks_for_internet_and_recovers() {
    use crate::dictionary::{Cache, Dictionary, OFFLINE};
    let dir = tempdir().unwrap();
    let path = dir.path().join("dictionary.db");
    let cache = Cache::default();
    let offline = cache.lookup(&path, "testword", |_| Err(OFFLINE.into()));
    assert_eq!(offline["reason"], OFFLINE);
    for (first, second, reason) in [
        (OFFLINE, "Word not found", "Lookup failed"),
        ("Word not found", OFFLINE, "Word not found"),
        ("HTTP 500", OFFLINE, "HTTP 500"),
    ] {
        let data = Dictionary::lookup("testword", |backup| {
            Err(if backup { second } else { first }.into())
        });
        assert_eq!(data["reason"], reason, "{first} {second}");
    }
    let empty = Dictionary::lookup("testword", |backup| {
        if backup {
            Ok("[]".into())
        } else {
            Err(OFFLINE.into())
        }
    });
    assert_eq!(empty["reason"], "Lookup failed");
    let ctx = Context::default();
    let _ = ctx.run(RawInput::default(), |ctx| {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(900., 700.));
        for (word, data, expected) in [
            ("testword", offline.clone(), OFFLINE),
            ("the", Default::default(), "AMERICAN"),
        ] {
            let mut popup = Dictionary {
                word: word.into(),
                result: (word == "testword").then_some(data),
                ..Default::default()
            };
            popup.show(ctx, screen, 100);
            let texts: Vec<_> = popup
                .card
                .iter()
                .filter_map(|shape| match shape {
                    Shape::Text(t) => Some(t.galley.text()),
                    _ => None,
                })
                .collect();
            assert!(texts.contains(&expected), "{texts:?}");
        }
    });
    let online = cache.lookup(&path, "testword", |backup| {
        if backup {
            Ok(
                r#"[{"word":"testword","meanings":[{"definitions":[{"definition":"sample"}]}]}]"#
                    .into(),
            )
        } else {
            Err(OFFLINE.into())
        }
    });
    assert_eq!(online["entries"][0]["definition"], "sample");
    assert_eq!(
        Cache::default().lookup(&path, "testword", |_| panic!()),
        online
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
                let left = t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.);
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
                Some((t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.), row))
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
        Ok(r#"{"tag_name":"v999.10.0","draft":false,"prerelease":false}"#.into())
    });
    assert_eq!(found.available.as_ref(), Some(&new));
    let restarted = UpdateCheck::check(home, || {
        Ok(r#"{"tag_name":"v999.11.0","draft":false,"prerelease":false}"#.into())
    });
    assert_eq!(restarted.available, Some(Version::new(999, 11, 0)));
    let offline = UpdateCheck::check(home, || Err("No internet"));
    assert_eq!(offline.failed, Some("No internet"));
    assert_eq!(offline.available, restarted.available);
    let current = UpdateCheck::check(home, || {
        Ok(
            serde_json::json!({"tag_name":format!("v{VERSION}"),"draft":false,"prerelease":false})
                .to_string(),
        )
    });
    assert!(current.failed.is_none() && current.available.is_none());
    let renewed = UpdateCheck::check(home, || {
        Ok(r#"{"tag_name":"v999.10.0","draft":false,"prerelease":false}"#.into())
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
        failed: Some("Couldn’t check"),
    })
    .unwrap();
    for _ in 0..3 {
        let _ = ctx.run(RawInput::default(), |ctx| app.update(ctx, &mut frame));
        assert!(app.checking.is_none() && app.updates.as_ref().is_some_and(|u| u.failed.is_some()));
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
        let check = UpdateCheck::check(home.path(), || Ok(body.into()));
        assert_eq!(check.failed, Some("Couldn’t check"), "{body}");
        assert!(check.available.is_none(), "{body}");
    }
    let old = UpdateCheck::check(home.path(), || {
        Ok(r#"{"tag_name":"v0.0.1","draft":false,"prerelease":false}"#.into())
    });
    assert!(old.failed.is_none() && old.available.is_none());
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
        (
            "HoverLibrary-macOS.zip",
            "HoverLibrary-Windows-Portable.zip",
        )
    } else if cfg!(target_os = "linux") {
        (
            "HoverLibrary-Linux-x86_64.zip",
            "HoverLibrary-Windows-Portable.zip",
        )
    } else {
        (
            "HoverLibrary-Windows-Portable.zip",
            "HoverLibrary-macOS.zip",
        )
    };
    let message = format!("{package}\nv999.0.0\n{:x}\n", Sha256::digest(&data));
    let sig = signer.sign(message.as_bytes()).to_bytes();
    let size = data.len() as u64;
    let quiet = |_| {};
    let signed = SignedRelease::new(&version, &data[..], size, &sig, &key, &quiet).unwrap();
    #[cfg(not(target_os = "macos"))]
    assert_eq!(signed.0, binary);
    #[cfg(target_os = "macos")]
    assert!(update::MacUpdate::new(tempdir().unwrap().path(), signed).is_err());
    let wrong = signer
        .sign(message.replace(package, other).as_bytes())
        .to_bytes();
    assert!(SignedRelease::new(&version, &data[..], size, &wrong, &key, &quiet).is_err());
    assert!(SignedRelease::new(&version, &data[..], size, &sig, &public, &quiet).is_err());
    let later = Version::new(999, 0, 1);
    assert!(SignedRelease::new(&later, &data[..], size, &sig, &key, &quiet).is_err());
    assert!(SignedRelease::new(&version, &data[..], size, &[], &key, &quiet).is_err());
    data.push(0);
    assert!(SignedRelease::new(&version, &data[..], size, &sig, &key, &quiet).is_err());
}

#[test]
fn update_check_names_the_reason_it_failed() {
    let home = tempdir().unwrap();
    let release = r#"{"tag_name":"v999.0.0","draft":false,"prerelease":false}"#;
    let found = UpdateCheck::check(home.path(), || Ok(release.into()));
    assert!(found.failed.is_none());
    for (reply, reason) in [
        (Err("No internet"), "No internet"),
        (Err("Couldn’t check"), "Couldn’t check"),
        (Ok("busy".to_owned()), "Couldn’t check"),
    ] {
        let failed = UpdateCheck::check(home.path(), || reply);
        assert_eq!(failed.failed, Some(reason));
        assert_eq!(failed.available, Some(Version::new(999, 0, 0)));
    }
}

#[test]
fn update_check_asks_only_the_github_api() {
    let sources = [include_str!("main.rs"), include_str!("update.rs")].concat();
    let addresses: Vec<_> = regex::Regex::new(r#""(https://[^"]*github[^"]*)""#)
        .unwrap()
        .captures_iter(&sources)
        .map(|found| found.get(1).unwrap().as_str().to_owned())
        .collect();
    let repository = "AidarSource/hoverlibrary-ebook-reader/releases";
    assert_eq!(
        addresses,
        [
            format!("https://api.github.com/repos/{repository}/latest"),
            format!("https://github.com/{repository}/download/v{{version}}/{{PACKAGE}}"),
        ]
    );
}

#[test]
fn update_download_reports_progress_and_a_lost_connection() {
    use ed25519_dalek::{Signer, SigningKey};
    use sha2::{Digest, Sha256};
    use std::{cell::RefCell, io::Read};
    use update::SignedRelease;
    let signer = SigningKey::from_bytes(&[7; 32]);
    let key = signer.verifying_key();
    let (name, magic) = if cfg!(target_os = "linux") {
        ("HoverLibrary/HoverLibrary", b"\x7fELF\x02\x01".as_slice())
    } else {
        ("HoverLibrary/HoverLibrary.exe", b"MZ".as_slice())
    };
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file(name, stored).unwrap();
    zip.write_all(magic).unwrap();
    zip.write_all(&vec![7; 4_000_000]).unwrap();
    let data = zip.finish().unwrap().into_inner();
    let size = data.len() as u64;
    let message = format!(
        "{}\nv999.0.0\n{:x}\n",
        update::PACKAGE,
        Sha256::digest(&data)
    );
    let sig = signer.sign(message.as_bytes()).to_bytes();
    let version = Version::new(999, 0, 0);
    for (total, last) in [(size, 90), (size * 2, 45), (size / 2, 90), (0, 90)] {
        let seen = RefCell::new(vec![]);
        let report = |done| seen.borrow_mut().push(done);
        assert!(SignedRelease::new(&version, &data[..], total, &sig, &key, &report).is_ok());
        let seen = seen.into_inner();
        assert_eq!(seen[0], 1);
        assert!(seen.is_sorted(), "{seen:?}");
        assert!(seen.last().unwrap().abs_diff(last) <= 1, "{seen:?}");
        if total == size {
            assert!((1..=90).all(|step| seen.contains(&step)), "{seen:?}");
        }
    }
    struct Cut;
    impl Read for Cut {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::ConnectionReset.into())
        }
    }
    let seen = RefCell::new(vec![]);
    let report = |done| seen.borrow_mut().push(done);
    let source = data[..size as usize / 2].chain(Cut);
    let lost = SignedRelease::new(&version, source, size, &sig, &key, &report);
    let reason = lost.err().unwrap().to_string();
    assert_eq!(
        reason,
        "The download stopped. Check your connection and try again."
    );
    assert!((44..=46).contains(seen.borrow().last().unwrap()));
}

#[test]
fn update_button_fills_with_live_progress() {
    use eframe::App as _;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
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
        failed: None,
    });
    let mut time = 0.;
    let mut draw = |app: &mut App| {
        time += 0.5;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 700.))),
            time: Some(time),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        let mut texts = vec![];
        let mut fill = None;
        for shape in out.shapes {
            match &shape.shape {
                Shape::Text(t) => texts.push(t.galley.text().to_owned()),
                Shape::Rect(r) if r.fill == Color32::from_rgb(226, 202, 166) => {
                    fill = Some(shape.clip_rect.intersect(r.rect).width() / r.rect.width());
                }
                _ => {}
            }
        }
        (texts, fill)
    };
    let (texts, fill) = draw(&mut app);
    assert!(texts.iter().any(|t| t == "Update and restart") && fill.is_none());
    let (tx, rx) = mpsc::channel();
    let progress = std::sync::Arc::new(AtomicU32::new(0));
    app.installing = Some((rx, progress.clone()));
    for (done, label) in [
        (0, "Preparing…"),
        (1, "Downloading…"),
        (42, "Downloading…"),
        (89, "Downloading…"),
        (90, "Installing…"),
        (98, "Installing…"),
        (100, "Installing…"),
    ] {
        progress.store(done, Relaxed);
        draw(&mut app);
        let (texts, fill) = draw(&mut app);
        for expected in [label, &format!("{done}%")] {
            assert!(texts.iter().any(|t| t == expected), "{expected} {texts:?}");
        }
        assert!(!texts.iter().any(|t| t == "Update and restart"));
        assert!((fill.unwrap() - done as f32 / 100.).abs() < 0.001, "{done}");
    }
    tx.send(Err(anyhow::anyhow!("The download stopped.")))
        .unwrap();
    draw(&mut app);
    assert!(app.installing.is_none() && app.error.contains("The download stopped."));
    app.error.clear();
    draw(&mut app);
    let (texts, fill) = draw(&mut app);
    assert!(texts.iter().any(|t| t == "Update and restart") && fill.is_none());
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
        failed: None,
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
        failed: None,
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
    for reason in ["No internet", "Couldn’t check"] {
        let (tx, rx) = mpsc::channel();
        app.checking = Some((rx, true));
        tx.send(UpdateCheck {
            available: None,
            failed: Some(reason),
        })
        .unwrap();
        let out = ctx.run(RawInput::default(), |ctx| app.update(ctx, &mut frame));
        assert!(
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text()==reason))
        );
    }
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
        failed: None,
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
        failed: None,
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

#[test]
#[ignore = "set HOVERLIBRARY_TRIAL to a build made with --features isolated"]
fn trial_starts_imports_scrolls_and_restarts() {
    use std::{
        panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
        process::Command,
    };
    let exe = std::path::absolute(env::var_os("HOVERLIBRARY_TRIAL").expect("HOVERLIBRARY_TRIAL"))
        .unwrap();
    #[cfg(windows)]
    if env::var_os("HOVERLIBRARY_TRIAL_DESKTOP").is_none() {
        use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
        use windows_sys::Win32::System::Threading::*;
        #[link(name = "user32")]
        unsafe extern "system" {
            fn CreateDesktopW(
                name: *const u16,
                device: *const u16,
                mode: *const u16,
                flags: u32,
                access: u32,
                security: *const u16,
            ) -> HANDLE;
            fn CloseDesktop(desktop: HANDLE) -> i32;
        }
        let name: Vec<_> = "HoverLibraryTrial\0".encode_utf16().collect();
        let program: Vec<_> = env::current_exe()
            .unwrap()
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        let mut args: Vec<_> =
            "trial --ignored --exact --nocapture tests::trial_starts_imports_scrolls_and_restarts\0"
                .encode_utf16()
                .collect();
        unsafe {
            env::set_var("HOVERLIBRARY_TRIAL_DESKTOP", "1");
            let desktop = CreateDesktopW(
                name.as_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                GENERIC_ALL,
                ptr::null(),
            );
            assert!(!desktop.is_null());
            let startup = STARTUPINFOW {
                cb: size_of::<STARTUPINFOW>() as u32,
                lpDesktop: name.as_ptr().cast_mut(),
                dwFlags: STARTF_USESTDHANDLES,
                hStdOutput: std::io::stdout().as_raw_handle(),
                hStdError: std::io::stderr().as_raw_handle(),
                ..Default::default()
            };
            let mut child = PROCESS_INFORMATION::default();
            let started = CreateProcessW(
                program.as_ptr(),
                args.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                1,
                0,
                ptr::null(),
                ptr::null(),
                &startup,
                &mut child,
            );
            assert!(started != 0, "{}", std::io::Error::last_os_error());
            let mut code = 1;
            WaitForSingleObject(child.hProcess, INFINITE);
            GetExitCodeProcess(child.hProcess, &mut code);
            CloseHandle(child.hThread);
            CloseHandle(child.hProcess);
            CloseDesktop(desktop);
            assert_eq!(code, 0);
        }
        return;
    }
    let screens = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/screenshots");
    fs::create_dir_all(&screens).unwrap();
    let temp = tempdir().unwrap();
    let home = temp.path();
    let library = home.join("library");
    fs::create_dir(&library).unwrap();
    let mut captures = std::collections::HashSet::new();
    let phases = if cfg!(windows) {
        &["setup", "reader", "shelf", "edit", "motion"][..]
    } else {
        &["setup", "reader", "shelf"]
    };
    for phase in phases.iter().copied() {
        if phase == "reader" {
            fs::write(
                home.join("trial.fb2"),
                STORY.replace(
                    "<p>First &amp; <emphasis>last</emphasis>.</p>",
                    &"<p>The quiet garden was full of flowers and trees in the morning.</p>"
                        .repeat(100),
                ),
            )
            .unwrap();
            let mut zip = ZipWriter::new(fs::File::create(home.join("trial.epub")).unwrap());
            for (name, text) in [
                (
                    "META-INF/container.xml",
                    "<container><rootfile full-path='book.opf'/></container>",
                ),
                (
                    "book.opf",
                    "<package><dc:title>Morning</dc:title><manifest><item id='a' href='a.xhtml'/></manifest><spine><itemref idref='a'/></spine></package>",
                ),
                (
                    "a.xhtml",
                    "<html><body><p>Morning in the garden.</p></body></html>",
                ),
            ] {
                zip.start_file(name, SimpleFileOptions::default()).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
            fs::write(home.join("probe"), "0").unwrap();
        }
        if phase == "shelf" {
            fs::rename(home.join("trial.fb2"), home.join("original.fb2")).unwrap();
        }
        if phase == "motion" {
            fs::rename(home.join("original.fb2"), home.join("trial.fb2")).unwrap();
            fs::remove_file(home.join("smoke")).unwrap();
            fs::remove_file(home.join("probe")).unwrap();
            fs::write(home.join("frames"), "").unwrap();
        } else {
            fs::write(home.join("smoke"), "").unwrap();
        }
        let _ = fs::remove_file(home.join("opened"));
        let mut app = Command::new(&exe).arg(home).spawn().unwrap();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut wait = |marker: &str| {
                let began = Instant::now();
                while !home.join(marker).exists() {
                    let status = app.try_wait().unwrap();
                    assert!(status.is_none(), "{phase} exited before {marker}");
                    assert!(
                        began.elapsed() < Duration::from_secs(15),
                        "{phase} {marker}"
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            };
            #[cfg(windows)]
            if phase == "motion" {
                wait("opened");
                let began = Instant::now();
                let mut shown = 0;
                while !home.join("frame_times").exists() {
                    let flushed = unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() };
                    assert!(flushed == 0 && began.elapsed() < Duration::from_secs(15));
                    shown += 1;
                }
                let refresh = f64::from(shown) / began.elapsed().as_secs_f64();
                std::thread::sleep(Duration::from_millis(100));
                let times: Vec<f64> = fs::read_to_string(home.join("frame_times"))
                    .unwrap()
                    .lines()
                    .map(|t| t.parse().unwrap())
                    .collect();
                let gaps: Vec<f64> = times.windows(2).map(|t| t[1] - t[0]).collect();
                let rate = gaps.len() as f64 / gaps.iter().sum::<f64>();
                let late = gaps.iter().filter(|gap| **gap > 1.5 / refresh).count();
                let longest = gaps.iter().copied().fold(0., f64::max) * 1000.;
                println!(
                    "Display {refresh:.1} Hz, app {rate:.1} Hz, {late} of {} frames late, longest {longest:.1} ms",
                    gaps.len()
                );
                assert!(rate > refresh * 0.9);
                return;
            }
            if phase == "reader" {
                wait("opened");
            }
            std::thread::sleep(Duration::from_millis(1200));
            #[cfg(windows)]
            if phase == "edit" {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
                let window = unsafe { FindWindowW(ptr::null(), w!("HoverLibrary Rust Trial")) };
                assert!(!window.is_null());
                for (keys, titles, files) in [
                    (
                        &[VK_END, VK_F2, VK_END, VK_BACK, VK_BACK, VK_BACK, VK_RETURN][..],
                        &["Quiet Garden", "Morn"][..],
                        &["Morn.epub", "QuietGarden.fb2"][..],
                    ),
                    (
                        &[VK_DELETE, VK_TAB, VK_TAB, VK_SPACE],
                        &["Quiet Garden"],
                        &["QuietGarden.fb2"],
                    ),
                ] {
                    for key in keys {
                        for (message, state) in [(WM_KEYDOWN, 1), (WM_KEYUP, 0xC0000001)] {
                            unsafe {
                                let code = MapVirtualKeyW((*key).into(), MAPVK_VK_TO_VSC) as isize;
                                PostMessageW(window, message, (*key).into(), state | code << 16);
                            }
                            let pause = if *key == VK_DELETE { 400 } else { 60 };
                            std::thread::sleep(Duration::from_millis(pause));
                        }
                    }
                    let began = Instant::now();
                    loop {
                        let named: Vec<String> = Connection::open(library.join("library.db"))
                            .unwrap()
                            .prepare("SELECT title FROM books ORDER BY id")
                            .unwrap()
                            .query_map([], |r| r.get(0))
                            .unwrap()
                            .map(Result::unwrap)
                            .collect();
                        let mut kept: Vec<String> = fs::read_dir(&library)
                            .unwrap()
                            .filter_map(|e| fs::read_dir(e.unwrap().path()).ok())
                            .flatten()
                            .map(|e| e.unwrap().file_name().into_string().unwrap())
                            .filter(|name| !name.starts_with("metadata.db"))
                            .collect();
                        kept.sort();
                        if named == titles && kept == files {
                            break;
                        }
                        assert!(
                            began.elapsed() < Duration::from_secs(5),
                            "{named:?} {kept:?}"
                        );
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    println!("Library after the keys: {titles:?}");
                }
                let mut animations = 1i32;
                unsafe {
                    SystemParametersInfoW(
                        SPI_GETCLIENTAREAANIMATION,
                        0,
                        ptr::from_mut(&mut animations).cast(),
                        0,
                    );
                }
                let fades = fs::read_to_string(home.join("overlays")).unwrap_or_default();
                assert_eq!(
                    fades.contains("menu 0.") && fades.contains("dismissal"),
                    animations != 0,
                    "{fades}"
                );
            }
            let mut inks = vec![];
            for offset in if phase == "reader" {
                &["0", "0.25", "0.5", "1"][..]
            } else {
                &[""]
            } {
                if phase == "reader" {
                    fs::write(home.join("probe"), offset).unwrap();
                    std::thread::sleep(Duration::from_millis(300));
                }
                fs::write(home.join("capture"), "").unwrap();
                wait("done");
                fs::remove_file(home.join("done")).unwrap();
                let bytes = fs::read(home.join("screen.png")).unwrap();
                fs::write(screens.join(format!("{phase}{offset}.png")), &bytes).unwrap();
                let image = image::load_from_memory(&bytes).unwrap().to_luma8();
                let (w, h) = image.dimensions();
                let paper = f64::from(image.get_pixel(w / 2, h - 30)[0]);
                let ink = image
                    .enumerate_pixels()
                    .filter(|(x, y, _)| {
                        (w / 5..w * 4 / 5).contains(x) && (h / 4..h * 3 / 4).contains(y)
                    })
                    .map(|(_, _, p)| (paper - f64::from(p[0])).abs())
                    .sum::<f64>();
                assert!(
                    ink > 0. && captures.insert(bytes),
                    "{phase}{offset} is blank or stale"
                );
                inks.push(ink);
            }
            println!("{phase} ink {inks:?}");
            assert!(inks.iter().all(|ink| (ink / inks[0] - 1.).abs() < 0.03));
            if phase == "setup" {
                let mut second = Command::new(&exe).arg(home).spawn().unwrap();
                let began = Instant::now();
                while second.try_wait().unwrap().is_none() {
                    if began.elapsed() > Duration::from_secs(10) {
                        second.kill().unwrap();
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                assert!(second.wait().unwrap().success());
                assert!(app.try_wait().unwrap().is_none());
                assert!(!home.join("library.txt").exists());
            }
            #[cfg(windows)]
            if phase == "shelf" {
                unsafe {
                    SetProcessDPIAware();
                    let window = FindWindowW(ptr::null(), w!("HoverLibrary Rust Trial"));
                    let mut area = RECT::default();
                    assert!(!window.is_null() && GetWindowRect(window, &mut area) != 0);
                    let hits: Vec<_> = (0..180)
                        .map(|x| {
                            let point = (area.right - x) as u16 as isize
                                | ((area.top + 20) as u16 as isize) << 16;
                            SendMessageW(window, WM_NCHITTEST, 0, point) as u32
                        })
                        .collect();
                    assert!(hits.contains(&HTMAXBUTTON) && hits.contains(&HTMINBUTTON));
                }
            }
        }));
        if result.is_err() {
            let _ = app.kill();
        }
        fs::write(home.join("stop"), "").unwrap();
        let status = app.wait().unwrap();
        fs::remove_file(home.join("stop")).unwrap();
        if let Err(error) = result {
            resume_unwind(error);
        }
        assert!(status.success(), "{phase} {status}");
        if phase != "setup" {
            let db = Connection::open(library.join("library.db")).unwrap();
            let titles: Vec<String> = db
                .prepare("SELECT title FROM books ORDER BY id")
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            let left = if phase == "edit" { 1 } else { 2 };
            assert_eq!(titles, ["Quiet Garden", "Morning"][..left]);
            let state: String = db
                .query_row("PRAGMA integrity_check", [], |r| r.get(0))
                .unwrap();
            assert_eq!(state, "ok");
            let copies = fs::read_dir(&library)
                .unwrap()
                .filter(|e| e.as_ref().unwrap().path().join("metadata.db").exists())
                .count();
            assert_eq!(copies, left);
        }
    }
}

#[test]
fn generated_covers_wrap_titles_between_words() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("sample.fb2");
    let title = "Quiet Garden Beside the Evening River";
    fs::write(&path, STORY.replace("Quiet Garden", title)).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Display", "Strong", "SemiBold", "Medium", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    for progress in [None, Some(0.5)] {
        if let Some(progress) = progress {
            lib.update(id, Change::Open).unwrap();
            lib.update(id, Change::Position(0, 0., progress)).unwrap();
        }
        let mut app = App::new(
            home.path().into(),
            Some(lib),
            Appearance::default(),
            Dialog::None,
            String::new(),
        );
        app.launch = Entrance::DURATION;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        let rows: Vec<String> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t)
                    if t.galley.job.sections[0].format.color
                        == Color32::from_rgba_unmultiplied(255, 255, 255, 245) =>
                {
                    Some(t.galley.rows.iter().map(|r| r.text().trim().to_owned()))
                }
                _ => None,
            })
            .flatten()
            .collect();
        assert!(rows.len() > 1);
        assert_eq!(rows.join(" "), title, "{rows:?}");
        lib = app.lib.unwrap();
    }
}

#[test]
fn interrupted_save_recovers_at_next_start() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(id, Change::Open).unwrap();
    lib.update(id, Change::Position(12, -4.5, 0.35)).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    lib.db
        .execute("ATTACH ? AS volume", [meta.to_str().unwrap()])
        .unwrap();
    lib.db
        .execute_batch("BEGIN; UPDATE books SET anchor=99; UPDATE volume.books SET anchor=99;")
        .unwrap();
    lib.db.cache_flush().unwrap();
    let index = root.path().join("library.db");
    let files = [
        root.path().join("library.db-journal"),
        meta.with_file_name("metadata.db-journal"),
        index.clone(),
        meta.clone(),
    ]
    .map(|p| (p.clone(), fs::read(p).unwrap()));
    drop(lib);
    for (p, bytes) in files {
        fs::write(p, bytes).unwrap();
    }
    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(lib.books[0].progress, Some(0.35));
    drop(lib);
    for p in [index, meta] {
        let db = Connection::open(p).unwrap();
        let saved: (i64, f64) = db
            .query_row("SELECT anchor,shift FROM books", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(saved, (12, -4.5));
    }
}

#[test]
fn lost_or_damaged_book_folder_keeps_every_book() {
    for damage in ["folder", "book", "missing", "empty", "garbage", "cut"] {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        for title in ["Other", "Quiet Garden"] {
            fs::write(&path, STORY.replace("Quiet Garden", title)).unwrap();
            lib.import(&path).unwrap();
        }
        let id = lib.books[0].id;
        lib.update(id, Change::Open).unwrap();
        lib.update(id, Change::Position(12, -4.5, 0.35)).unwrap();
        let file = lib.books[0].file.clone().unwrap();
        let meta = lib.books[0].dir.join("metadata.db");
        drop(lib);
        let good = fs::read(&meta).unwrap();
        match damage {
            "folder" => fs::remove_dir_all(meta.parent().unwrap()).unwrap(),
            "book" => {
                fs::remove_file(&file).unwrap();
                fs::remove_file(&meta).unwrap();
            }
            "missing" => fs::remove_file(&meta).unwrap(),
            "empty" => fs::write(&meta, "").unwrap(),
            "garbage" => fs::write(&meta, [7; 4096]).unwrap(),
            _ => fs::write(&meta, &good[..good.len() / 2]).unwrap(),
        }
        let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
        assert_eq!(lib.books.len(), 2, "{damage}");
        assert_eq!(lib.books[0].progress, Some(0.35));
        assert_eq!(lib.books[0].file.is_some(), file.exists());
        let db = Connection::open(&meta).unwrap();
        let saved: (i64, String) = db
            .query_row("SELECT anchor,title FROM books", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(saved, (12, "Quiet Garden".into()));
        drop(db);
        assert_eq!(lib.import(&path).unwrap(), id);
        assert_eq!(
            fs::read_to_string(lib.books[0].file.as_ref().unwrap()).unwrap(),
            STORY
        );
        lib.update(id, Change::Position(20, 0., 0.5)).unwrap();
        lib.remove(id).unwrap();
        assert!(!meta.parent().unwrap().exists());
    }
}

#[test]
fn damaged_folder_missing_from_index_is_reported() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    lib.import(&path).unwrap();
    let dir = lib.books[0].dir.clone();
    drop(lib);
    fs::remove_file(root.path().join("library.db")).unwrap();
    fs::write(dir.join("metadata.db"), [7; 4096]).unwrap();
    let error = Library::open(home.path(), root.path(), None, true)
        .err()
        .unwrap();
    let name = dir.file_name().unwrap().to_str().unwrap();
    assert!(error.to_string().contains(name), "{error}");
    assert_eq!(fs::read(dir.join("metadata.db")).unwrap(), [7; 4096]);
}

#[test]
fn copied_book_folder_opens_with_the_latest_position() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let dir = lib.books[0].dir.clone();
    let copy = root
        .path()
        .join(format!("Older-{}", &lib.books[0].digest[..12]));
    fs::create_dir(&copy).unwrap();
    for name in ["metadata.db", "QuietGarden.fb2"] {
        fs::copy(dir.join(name), copy.join(name)).unwrap();
    }
    let old = std::time::SystemTime::now() - Duration::from_secs(60);
    fs::File::options()
        .write(true)
        .open(copy.join("metadata.db"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    lib.update(id, Change::Position(12, -4.5, 0.35)).unwrap();
    drop(lib);
    for index in [true, false] {
        if !index {
            fs::remove_file(root.path().join("library.db")).unwrap();
        }
        let lib = Library::open(home.path(), root.path(), None, true).unwrap();
        assert_eq!(lib.books.len(), 1);
        assert_eq!(lib.books[0].progress, Some(0.35));
        assert_eq!(lib.books[0].dir, dir);
        assert!(copy.join("QuietGarden.fb2").exists());
    }
}

#[test]
fn damaged_index_rebuilds_from_book_folders() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    for n in 0..5 {
        let story = STORY.replace("Quiet Garden", &format!("Book {n}"));
        let text = "<p>Garden text by the river</p>".repeat(400);
        fs::write(&path, story.replace("First", &text)).unwrap();
        lib.import(&path).unwrap();
    }
    let id = lib.books[0].id;
    lib.update(id, Change::Open).unwrap();
    let title = lib.books[0].title.clone();
    drop(lib);
    let index = root.path().join("library.db");
    let good = fs::read(&index).unwrap();
    let mut rebuilt = 0;
    for page in 0..=good.len() / 4096 {
        let mut bad = good.clone();
        if page * 4096 < good.len() {
            bad[page * 4096..(page + 1) * 4096].fill(0xa5);
        } else {
            bad.clear();
        }
        fs::write(&index, bad).unwrap();
        let lib = Library::open(home.path(), root.path(), None, true).unwrap();
        assert_eq!(lib.books.len(), 5, "page {page}");
        assert_eq!(lib.books[0].title, title);
        if let Some(damaged) = &lib.recovered {
            rebuilt += 1;
            fs::remove_file(damaged).unwrap();
        }
    }
    assert!(rebuilt > 3);
}

#[test]
fn case_only_rename_works_in_every_alphabet() {
    for (first, second) in [
        ("QUIET GARDEN", "Quiet Garden"),
        ("ТИХИЙ САД", "Тихий Сад"),
        ("ÉTÉ", "Été"),
    ] {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        fs::write(&path, STORY.replace("Quiet Garden", first)).unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
        lib.update(id, Change::Rename(second)).unwrap();
        let name = format!("{}.fb2", second.replace(' ', ""));
        assert_eq!(
            lib.books[0].file.as_ref().unwrap().file_name().unwrap(),
            name.as_str()
        );
        let names: Vec<_> = fs::read_dir(&lib.books[0].dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(names.contains(&name), "{names:?}");
    }
}

#[test]
fn deleted_book_returns_beside_personal_files() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let dir = lib.books[0].dir.clone();
    let notes = dir.join("notes.txt");
    fs::write(&notes, "mine").unwrap();
    lib.remove(id).unwrap();
    let id = lib.import(&path).unwrap();
    assert_eq!(lib.books[0].dir, dir);
    lib.update(id, Change::Open).unwrap();
    drop(lib);
    let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(
        fs::read_to_string(lib.books[0].file.as_ref().unwrap()).unwrap(),
        STORY
    );
    lib.remove(id).unwrap();
    fs::write(dir.join("QuietGarden.fb2"), "leave alone").unwrap();
    assert!(lib.import(&path).is_err());
    assert!(lib.books.is_empty());
    assert_eq!(
        fs::read_to_string(dir.join("QuietGarden.fb2")).unwrap(),
        "leave alone"
    );
    assert_eq!(fs::read_to_string(notes).unwrap(), "mine");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[test]
fn shelf_order_matches_next_start() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let mut seed = 99u64;
    for step in 0..120 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let pick = (seed >> 33) as usize;
        let action = if lib.books.len() < 3 { 0 } else { pick % 6 };
        let id = lib
            .books
            .get((pick >> 8) % lib.books.len().max(1))
            .map(|b| b.id);
        match action {
            0 | 1 => {
                fs::write(
                    &path,
                    STORY.replace("Quiet Garden", &format!("Book {step}")),
                )
                .unwrap();
                lib.import(&path).unwrap();
            }
            2 | 3 => lib.update(id.unwrap(), Change::Open).unwrap(),
            4 => lib.remove(id.unwrap()).unwrap(),
            _ => {
                let first = lib.books[0].id;
                lib.remove(first).unwrap();
            }
        }
        let next = Library::open(home.path(), root.path(), None, true).unwrap();
        assert_eq!(
            lib.books.iter().map(|b| b.id).collect::<Vec<_>>(),
            next.books.iter().map(|b| b.id).collect::<Vec<_>>(),
            "step {step} action {action}"
        );
        if step % 7 == 0 {
            lib = next;
        }
    }
}

#[test]
fn folder_messages_and_hidden_system_files() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    for path in [root.path().join("gone"), root.path().into()] {
        let error = Library::open(home.path(), &path, None, true).err().unwrap();
        assert!(error.to_string().contains("Reconnect the drive"), "{error}");
    }
    fs::write(root.path().join("Desktop.ini"), "[.ShellClassInfo]").unwrap();
    let lib = Library::open(home.path(), root.path(), None, false).unwrap();
    assert!(lib.books.is_empty());
    drop(lib);
    fs::remove_file(root.path().join("library.db")).unwrap();
    fs::write(root.path().join("notes.txt"), "").unwrap();
    assert!(Library::open(home.path(), root.path(), None, false).is_err());
}

#[cfg(windows)]
#[test]
fn files_held_by_other_programs_never_lock_the_library() {
    use std::os::windows::fs::OpenOptionsExt;
    for held in ["book", "metadata", "folder"] {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        fs::write(&path, STORY).unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
        lib.update(id, Change::Position(12, -4.5, 0.35)).unwrap();
        let dir = lib.books[0].dir.clone();
        let target = match held {
            "book" => lib.books[0].file.clone().unwrap(),
            "metadata" => dir.join("metadata.db"),
            _ => dir.clone(),
        };
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(if held == "metadata" { 0 } else { 3 })
            .custom_flags(0x0200_0000)
            .open(target)
            .unwrap();
        if held == "folder" {
            lib.remove(id).unwrap();
            assert!(lib.books.is_empty());
            continue;
        }
        if held == "book" {
            assert!(lib.update(id, Change::Rename("New Name")).is_err());
        }
        drop(lib);
        let lib = Library::open(home.path(), root.path(), None, true).unwrap();
        assert_eq!(lib.books[0].dir, dir);
        assert_eq!(lib.books[0].progress, Some(0.35));
        assert!(lib.books[0].file.as_ref().unwrap().exists());
        drop(lib);
        drop(lock);
        let lib = Library::open(home.path(), root.path(), None, true).unwrap();
        assert_eq!(dir.exists(), held == "metadata");
        assert!(lib.books[0].dir.join("metadata.db").exists());
        assert!(lib.books[0].file.as_ref().unwrap().exists());
    }
}

#[cfg(windows)]
#[test]
fn long_library_paths_keep_books_usable() {
    for length in [120, 160, 170, 200, 215] {
        let home = tempdir().unwrap();
        let base = tempdir().unwrap();
        let mut root = base.path().to_path_buf();
        while root.as_os_str().len() + 40 < length {
            root.push("abcdefghijklmnopqrs");
        }
        root.push("z".repeat(length - root.as_os_str().len() - 1));
        fs::create_dir_all(&root).unwrap();
        let path = home.path().join("test.fb2");
        let title = "Длинное😀".repeat(9);
        fs::write(&path, STORY.replace("Quiet Garden", &title)).unwrap();
        let mut lib = Library::open(home.path(), &root, None, false).unwrap();
        let id = lib.import(&path).unwrap();
        lib.update(id, Change::Open).unwrap();
        lib.update(id, Change::Position(12, -4.5, 0.35)).unwrap();
        drop(lib);
        let mut lib = Library::open(home.path(), &root, None, true).unwrap();
        assert_eq!(lib.books[0].title, title);
        assert_eq!(lib.books[0].progress, Some(0.35));
        lib.remove(id).unwrap();
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    }
}

#[cfg(windows)]
#[test]
fn reader_toolbar_stays_while_pointing_at_native_caption_buttons() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let path = home.path().join("sample.fb2");
    fs::write(&path, STORY).unwrap();
    let book = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, book).unwrap();
    reader.greeting = false;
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
        failed: None,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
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
    let mut time = 0.;
    for (message, target, event, revealed) in [
        (0, 0, Event::PointerMoved(pos2(1111., 20.)), true),
        (WM_NCMOUSEMOVE, HTMAXBUTTON, Event::PointerGone, true),
        (WM_NCMOUSEMOVE, HTMINBUTTON, Event::PointerGone, true),
        (WM_NCMOUSELEAVE, 0, Event::PointerGone, false),
    ] {
        if message != 0 {
            unsafe { caption(ptr::null_mut(), message, target as usize, 0, 0, 0) };
        }
        let mut events = vec![event];
        for _ in 0..40 {
            time += 0.01;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                time: Some(time),
                focused: true,
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        }
        assert_eq!(app.revealed, revealed, "{message:#x} {target}");
    }
}

#[test]
fn tab_key_keeps_hover_and_reading_keys_working() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let path = home.path().join("sample.fb2");
    fs::write(&path, STORY).unwrap();
    let book = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, book).unwrap();
    reader.greeting = false;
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
        failed: None,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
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
    let mut point = Pos2::ZERO;
    for key in [None, Some(Key::Tab), None, Some(Key::Plus)] {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            ..Default::default()
        };
        if let Some(key) = key {
            input.events.push(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
        } else if point != Pos2::ZERO {
            input.events.push(Event::PointerMoved(point));
        }
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        if let Some(at) = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Chapter One" => Some(t.pos),
            _ => None,
        }) {
            point = at + vec2(20., 20.);
        }
        if key.is_none() && ctx.input(|i| i.pointer.hover_pos().is_some()) {
            assert_eq!(app.reader.as_ref().unwrap().dictionary.word, "Chapter");
        }
    }
    assert_eq!(app.look.zoom, 105);
}

#[test]
fn soft_hyphens_stay_hidden_and_keep_words_whole() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY.replace("Chapter One", "dic&shy;tion\u{ad}ary")).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.font_data.insert(
            name.into(),
            FontData::from_static(include_bytes!("../fonts/OpenSans-Bold.ttf")).into(),
        );
        fonts
            .families
            .insert(FontFamily::Name(name.into()), vec![name.into()]);
    }
    ctx.set_fonts(fonts);
    let mut widths = vec![];
    for stored in ["dictionary", "dic\u{ad}tion\u{ad}ary", ""] {
        if !stored.is_empty() {
            let book = format!("<p class=\"h2\">{stored}</p>");
            lib.db
                .execute("UPDATE books SET content=?", [book])
                .unwrap();
        } else {
            lib.remove(id).unwrap();
            lib.import(&path).unwrap();
        }
        let book = lib.books[0].id;
        let mut reader = Reader::open(&mut lib, book).unwrap();
        assert!(!stored.is_empty() || !reader.src.contains('\u{ad}'));
        let mut points = vec![pos2(1., 1.)];
        for n in 0..4 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
                focused: true,
                events: vec![Event::PointerMoved(points[n])],
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    reader
                        .show(ui, &mut lib, &mut Appearance::default(), true, false, false)
                        .unwrap();
                });
            });
            if n == 0 {
                let title = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text().starts_with("dic") => Some(t),
                        _ => None,
                    })
                    .unwrap();
                widths.push(title.galley.size().x);
                for share in [0.1, 0.5, 0.9] {
                    let area = title.galley.rect;
                    points.push(title.pos + area.min.to_vec2() + area.size() * vec2(share, 0.5));
                }
            } else {
                assert_eq!(reader.dictionary.word, "dictionary");
            }
        }
    }
    assert_eq!(widths, [widths[0]; 3]);
    let mut content = String::new();
    let mut anchor = 0;
    for n in 0..60 {
        let text = format!("dic\u{ad}tion\u{ad}ary {n}");
        if n < 40 {
            anchor += text.encode_utf16().count() + 1;
        }
        content += &format!("<p>{text}</p>");
    }
    lib.db
        .execute(
            "UPDATE books SET content=?,anchor=?,shift=-5",
            rusqlite::params![content, anchor as i64],
        )
        .unwrap();
    let book = lib.books[0].id;
    let mut reader = Reader::open(&mut lib, book).unwrap();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
        ..Default::default()
    };
    let out = ctx.run(input, |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            reader
                .show(ui, &mut lib, &mut Appearance::default(), true, false, false)
                .unwrap();
        });
    });
    let first = out.shapes.iter().find_map(|s| match &s.shape {
        Shape::Text(t) if t.pos.y >= s.clip_rect.top() => Some(t.galley.text()),
        _ => None,
    });
    assert!(first.is_some_and(|t| t.ends_with(" 40")), "{first:?}");
}

#[cfg(windows)]
#[test]
fn windows_shows_the_application_name() {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::*;
    let exe = env::current_exe().unwrap();
    let exe: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    for field in [
        w!("\\StringFileInfo\\000004b0\\FileDescription"),
        w!("\\StringFileInfo\\000004b0\\ProductName"),
    ] {
        unsafe {
            let size = GetFileVersionInfoSizeW(exe.as_ptr(), ptr::null_mut());
            let mut data = vec![0u8; size as usize];
            let read = GetFileVersionInfoW(exe.as_ptr(), 0, size, data.as_mut_ptr().cast());
            assert_ne!(read, 0);
            let mut text = ptr::null_mut();
            let mut length = 0;
            assert_ne!(
                VerQueryValueW(data.as_ptr().cast(), field, &mut text, &mut length),
                0
            );
            let text = std::slice::from_raw_parts(text.cast::<u16>(), length as usize - 1);
            assert_eq!(String::from_utf16_lossy(text), APP_NAME);
        }
    }
}

#[test]
fn far_pages_of_long_books_still_move() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..7000)
        .map(|n| format!("<p>{n} garden</p>"))
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let anchor = 12
        + (0..6200)
            .map(|n| format!("{n} garden").len() + 1)
            .sum::<usize>();
    let mut a = Appearance {
        zoom: 200,
        ..Appearance::default()
    };
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut events = vec![];
    for key in [Key::PageDown, Key::PageUp, Key::Space, Key::ArrowDown] {
        events.push(Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
    }
    for (unit, y) in [(MouseWheelUnit::Line, -1.), (MouseWheelUnit::Point, -60.)] {
        events.push(Event::MouseWheel {
            unit,
            delta: vec2(0., y),
            modifiers: Modifiers::NONE,
        });
    }
    for event in events {
        lib.update(id, Change::Position(anchor, -5., 0.9)).unwrap();
        let mut reader = Reader::open(&mut lib, id).unwrap();
        let mut tops = vec![];
        for n in 0..40 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
                focused: true,
                events: if n == 1 { vec![event.clone()] } else { vec![] },
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    reader
                        .show(ui, &mut lib, &mut a, true, true, false)
                        .unwrap();
                });
            });
            std::thread::sleep(Duration::from_millis(5));
            tops.push(out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.pos.y >= 0. => {
                    let number = t.galley.text().split_whitespace().next()?.parse::<usize>();
                    Some((number.ok()?, t.pos.y))
                }
                _ => None,
            }));
        }
        assert_eq!(tops[0], Some((6200, 5.)));
        assert_ne!(tops[0], tops[39], "{event:?} did nothing far into the book");
    }
}

#[test]
fn painted_paragraphs_keep_their_measured_height_at_fractional_scales() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let words = [
        "quiet",
        "garden",
        "path",
        "river",
        "light",
        "stone",
        "morning",
        "window",
        "letter",
        "house",
        "walked",
        "slowly",
        "under",
        "old",
        "trees",
        "a",
        "of",
        "the",
        "extraordinary",
        "remembering",
        "it",
        "was",
        "in",
        "I",
    ];
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut body = String::new();
    for n in 0..900 {
        body.push_str("<p>paragraph");
        for _ in 0..12 + n % 70 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            body.push(' ');
            body.push_str(words[(seed % 24) as usize]);
        }
        body.push_str("</p>");
    }
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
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
    let mut wrong = vec![];
    for (pixels, ratio) in [
        (857., 1.25),
        (1021., 1.25),
        (1217., 1.5),
        (1340., 1.5),
        (1167., 1.75),
        (1281., 2.),
    ] {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(pixels / ratio, 400000.),
            )),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(ratio);
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, &mut lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        });
        let areas: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with("paragraph") => {
                    Some(Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(areas.len(), 900);
        for pair in areas.windows(2) {
            let gap = pair[1].top() - pair[0].bottom();
            if !(14. ..=16.).contains(&gap) {
                wrong.push((ratio, gap));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} paragraph gaps are not 15 px: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(3)]
    );
}

#[test]
fn paragraphs_do_not_shake_while_scrolling() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..400)
        .map(|n| format!("<p>{n} garden</p>"))
        .collect::<String>();
    fs::write(
        &path,
        STORY
            .replace("<title><p>Chapter One</p></title>", "")
            .replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let anchor = (0..250)
        .map(|n| format!("{n} garden").len() + 1)
        .sum::<usize>();
    lib.update(id, Change::Position(anchor, -5., 0.6)).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let mut a = Appearance {
        zoom: 115,
        ..Appearance::default()
    };
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut gaps = HashMap::new();
    let mut tops = vec![];
    for n in 0..300 {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            focused: true,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(1.5);
        if n == 1 {
            input.events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -900.),
                modifiers: Modifiers::NONE,
            });
        }
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, &mut lib, &mut a, true, true, false)
                    .unwrap();
            });
        });
        let rows: Vec<(usize, i64)> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => {
                    let number = t.galley.text().split_whitespace().next()?.parse::<usize>();
                    Some((number.ok()?, (t.pos.y * 1.5).round() as i64))
                }
                _ => None,
            })
            .collect::<std::collections::BTreeMap<_, _>>()
            .into_iter()
            .collect();
        for pair in rows.windows(2) {
            let gap = pair[1].1 - pair[0].1;
            let first = *gaps.entry(pair[0].0).or_insert(gap);
            assert_eq!(gap, first, "paragraph {} shook in frame {n}", pair[1].0);
        }
        tops.push(rows[0].0);
    }
    assert!(tops[299] > tops[0] + 5);
}

#[test]
fn missing_library_alerts_once_and_keeps_the_page() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(
        &path,
        STORY.replace("First", &"<p>Garden text</p>".repeat(120)),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    let away = meta.with_extension("away");
    let reader = Reader::open(&mut lib, id).unwrap();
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
        failed: None,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display",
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
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let mut width = 1180.;
    let mut tick = |app: &mut App, width: f32, event: Option<Event>| {
        std::thread::sleep(Duration::from_millis(4));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
            focused: true,
            events: event.into_iter().collect(),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        out.shapes
            .iter()
            .filter(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Garden text"))
            .count()
    };
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0., -1.),
        modifiers: Modifiers::NONE,
    };
    tick(&mut app, width, None);
    fs::rename(&meta, &away).unwrap();
    tick(&mut app, width, Some(wheel.clone()));
    let began = Instant::now();
    while app.error.is_empty() && began.elapsed() < Duration::from_secs(4) {
        tick(&mut app, width, None);
    }
    assert!(matches!(app.dialog, Dialog::Leave(false)), "{}", app.error);
    tick(&mut app, width, Some(key(Key::Enter)));
    assert!(app.error.is_empty() && matches!(app.dialog, Dialog::None));
    tick(&mut app, width, Some(wheel));
    let mut painted = 0;
    for n in 0..250 {
        if n == 240 {
            width = 1000.;
        }
        painted = tick(&mut app, width, None);
        assert!(app.error.is_empty(), "alert returned: {}", app.error);
    }
    assert!(painted > 5);
    fs::rename(&away, &meta).unwrap();
    tick(&mut app, width, Some(key(Key::Escape)));
    assert!(app.reader.is_none() && app.error.is_empty());
    let saved =
        app.lib
            .as_ref()
            .unwrap()
            .db
            .query_row("SELECT anchor FROM books WHERE id=?", [id], |r| {
                r.get::<_, i64>(0)
            });
    assert!(saved.unwrap() > 0);
}

#[test]
fn held_arrow_stops_when_an_alert_opens() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(
        &path,
        STORY.replace("First", &"<p>Garden text</p>".repeat(400)),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let reader = Reader::open(&mut lib, id).unwrap();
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
        failed: None,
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
    let mut views = vec![];
    for n in 0..260 {
        let key = match n {
            2 => Some((Key::ArrowDown, true)),
            62 => Some((Key::ArrowDown, false)),
            64 => Some((Key::Enter, true)),
            _ => None,
        };
        if n == 60 {
            app.error = "Couldn’t save to the library\ntest".into();
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events: key
                .map(|(key, pressed)| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        std::thread::sleep(Duration::from_millis(5));
        if n >= 200 {
            views.push(
                out.shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == "Garden text" => Some(t.pos.y),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
            );
        }
    }
    assert!(app.error.is_empty());
    assert!(
        !views[0].is_empty() && views.iter().all(|v| *v == views[0]),
        "the page kept scrolling after the key was released"
    );
}

#[test]
fn short_windows_keep_the_shelf_open() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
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
    app.updates = Some(UpdateCheck {
        available: None,
        failed: None,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Display", "Inter", "Strong", "SemiBold", "Medium"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    for height in [440., 180., 60.] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(560., height))),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        assert!(!out.shapes.is_empty());
    }
}

#[test]
fn scrollbar_press_in_a_tiny_window_keeps_a_valid_position() {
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
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let pos = pos2(692., 70.);
    for events in [
        vec![],
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    ] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700., 128.))),
            focused: true,
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, &mut lib, &mut Appearance::default(), true, true, false)
                    .unwrap();
            });
        });
    }
    reader.save(&mut lib).unwrap();
    assert!((0. ..=1.).contains(&lib.books[0].progress.unwrap()));
}

#[test]
fn menu_and_rename_clicks_never_reach_books_below() {
    use eframe::App as _;
    let mut frame = eframe::Frame::_new_kittest();
    for (button, point) in [
        (PointerButton::Secondary, vec2(80., 100.)),
        (PointerButton::Primary, vec2(170., 270.)),
    ] {
        for (label, place) in [
            ("Open", 0.05),
            ("Open", 0.95),
            ("Rename", 0.5),
            ("Rename", 0.95),
            ("Delete from Library…", 0.5),
            ("Delete from Library…", 0.95),
            ("", 0.),
        ] {
            let home = tempdir().unwrap();
            let root = tempdir().unwrap();
            let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
            for n in 0..12 {
                let path = home.path().join("test.fb2");
                fs::write(&path, STORY.replace("Quiet Garden", &format!("Book {n}"))).unwrap();
                lib.import(&path).unwrap();
            }
            let id = lib.books[1].id;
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
                failed: None,
            });
            let ctx = Context::default();
            let mut fonts = FontDefinitions::default();
            for name in [
                "Display",
                "Strong",
                "SemiBold",
                "Medium",
                "Icons",
                "Regular",
                "Bold",
                "Italic",
                "BoldItalic",
            ] {
                let family = fonts.families[&FontFamily::Proportional].clone();
                fonts.families.insert(FontFamily::Name(name.into()), family);
            }
            ctx.set_fonts(fonts);
            let item = pos2(246., 96.);
            let mut target = item + point;
            let mut button = button;
            for step in 0..2 {
                if step == 1 {
                    assert!(Popup::is_any_open(&ctx));
                    if label.is_empty() {
                        target = item + vec2(3. * 230. + 80., 100.);
                    }
                    button = PointerButton::Primary;
                }
                for n in 0..4 {
                    let input = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                        focused: true,
                        events: match n {
                            0 => vec![Event::PointerMoved(target)],
                            1 | 2 => vec![Event::PointerButton {
                                pos: target,
                                button,
                                pressed: n == 1,
                                modifiers: Modifiers::NONE,
                            }],
                            _ => vec![],
                        },
                        ..Default::default()
                    };
                    let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
                    if step == 0
                        && n == 3
                        && let Some(row) = out.shapes.iter().rev().find_map(|s| match &s.shape {
                            Shape::Text(t) if t.galley.text() == label => Some(t),
                            _ => None,
                        })
                    {
                        target = row.pos + vec2(170. * place - 12., row.galley.size().y / 2.);
                    }
                }
            }
            assert!(!Popup::is_any_open(&ctx));
            let opened = app.reader.as_ref().map(|r| r.id);
            assert_eq!(opened, (label == "Open").then_some(id), "{label} {place}");
            let named = app.naming.as_ref().map(|n| n.0);
            assert_eq!(named, (label == "Rename").then_some(id));
            assert_eq!(
                matches!(&app.dialog, Dialog::Delete(book, _) if *book == id),
                label.starts_with("Delete")
            );
            if label != "Rename" {
                continue;
            }
            for (point, pressed) in [
                (vec2(60., 270.), true),
                (vec2(60., 270.), false),
                (vec2(180., 270.), true),
                (vec2(180., 270.), false),
            ] {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                    focused: true,
                    events: vec![
                        Event::PointerMoved(item + point),
                        Event::PointerButton {
                            pos: item + point,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| app.update(ctx, &mut frame));
                assert!(app.reader.is_none() && !Popup::is_any_open(&ctx));
                assert_eq!(app.naming.as_ref().map(|n| n.0), Some(id));
            }
        }
    }
}

#[test]
fn delete_needs_its_own_confirmation() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    for n in 0..12 {
        let path = home.path().join("test.fb2");
        let title = if n == 11 { "Long title " } else { "Book " };
        let title = format!("{}{n}", title.repeat(if n == 11 { 180 } else { 1 }));
        fs::write(&path, STORY.replace("Quiet Garden", &title)).unwrap();
        lib.import(&path).unwrap();
    }
    let long = (lib.books[0].id, lib.books[0].title.clone());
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
        failed: None,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Display", "Strong", "SemiBold", "Medium", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let mut run = |app: &mut App, events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes
    };
    app.dialog = Dialog::Delete(long.0, long.1);
    let mut button = Rect::NOTHING;
    for _ in 0..3 {
        for shape in run(&mut app, vec![]) {
            if let Shape::Text(t) = shape.shape
                && t.galley.text() == "Delete"
            {
                button = Rect::from_min_size(t.pos, t.galley.size());
            }
        }
    }
    assert!(button.max.y < 780., "{button:?}");
    app.dialog = Dialog::Delete(app.lib.as_ref().unwrap().books[3].id, "Book".into());
    for _ in 0..3 {
        for shape in run(&mut app, vec![]) {
            if let Shape::Text(t) = shape.shape
                && t.galley.text() == "Delete"
            {
                button = Rect::from_min_size(t.pos, t.galley.size());
            }
        }
    }
    app.dialog = Dialog::None;
    run(&mut app, vec![]);
    let mut at = button.center() - vec2(60., 100.);
    for attempt in 0..2 {
        for n in 0..4 {
            let events = match n {
                0 => vec![Event::PointerMoved(at)],
                1 | 2 => vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Secondary,
                    pressed: n == 1,
                    modifiers: Modifiers::NONE,
                }],
                _ => vec![],
            };
            for shape in run(&mut app, events) {
                if n == 3
                    && attempt == 0
                    && let Shape::Text(t) = shape.shape
                    && t.galley.text() == "Delete from Library…"
                {
                    at += button.center() - (t.pos + t.galley.size() / 2.);
                }
            }
        }
        if attempt == 0 {
            run(
                &mut app,
                vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            run(&mut app, vec![]);
        }
    }
    let at = button.center();
    for click in 0..3 {
        if click == 2 {
            std::thread::sleep(Duration::from_millis(520));
        }
        run(&mut app, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run(
                &mut app,
                vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        run(&mut app, vec![]);
        let count = app.lib.as_ref().unwrap().books.len();
        assert_eq!(count, if click < 2 { 12 } else { 11 }, "click {click}");
        assert_eq!(matches!(app.dialog, Dialog::Delete(..)), click < 2);
        assert!(app.reader.is_none());
    }
    app.dialog = Dialog::Delete(app.lib.as_ref().unwrap().books[3].id, "Book".into());
    let mut rings = vec![];
    for key in [None, Some(Key::Tab), Some(Key::Tab)] {
        for step in 0..2 {
            let key = key.filter(|_| step == 0).map(|key| Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            let shapes = run(&mut app, key.into_iter().collect());
            if step == 1 {
                rings.extend(shapes.into_iter().filter_map(|s| match s.shape {
                    Shape::Rect(r) if r.stroke.width == 3. && r.rect.height() == 34. => {
                        Some(r.rect.left())
                    }
                    _ => None,
                }));
            }
        }
    }
    assert_eq!(rings.len(), 3, "{rings:?}");
    assert!(rings[0] == rings[1] && rings[2] > rings[1]);
    assert_eq!(app.lib.as_ref().unwrap().books.len(), 11);
}

#[test]
fn rename_field_works_every_time_and_stays_in_view() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    for n in 0..12 {
        let path = home.path().join("test.fb2");
        fs::write(&path, STORY.replace("Quiet Garden", &format!("Book {n}"))).unwrap();
        lib.import(&path).unwrap();
    }
    let ids: Vec<_> = lib.books.iter().map(|b| b.id).collect();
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
        failed: None,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display",
        "Strong",
        "SemiBold",
        "Medium",
        "Icons",
        "Regular",
        "Bold",
        "Italic",
        "BoldItalic",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let mut run = |app: &mut App, events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.update(ctx, &mut frame))
    };
    let press = |key, repeat| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers: Modifiers::NONE,
    };
    run(&mut app, vec![]);
    app.selected = Some(ids[1]);
    for (typed, finish, title) in [
        ("Ignored", Key::Escape, "Book 10"),
        ("New name", Key::Enter, "New name"),
        ("Ignored", Key::Escape, "New name"),
    ] {
        run(&mut app, vec![press(Key::F2, false)]);
        for _ in 0..3 {
            run(&mut app, vec![]);
            assert_eq!(app.naming.as_ref().map(|n| n.0), Some(ids[1]), "{title}");
        }
        run(&mut app, vec![Event::Text(typed.into())]);
        for _ in 0..5 {
            run(&mut app, vec![press(finish, true)]);
        }
        assert!(app.naming.is_none() && app.reader.is_none(), "{title}");
        assert_eq!(app.lib.as_ref().unwrap().books[1].title, title);
    }
    app.selected = Some(ids[11]);
    run(&mut app, vec![press(Key::F2, false)]);
    for _ in 0..60 {
        run(&mut app, vec![]);
        std::thread::sleep(Duration::from_millis(12));
    }
    let shapes = run(&mut app, vec![]).shapes;
    let field = shapes.iter().find_map(|s| match &s.shape {
        Shape::Rect(r) if r.stroke.width == 3. => Some(r.rect),
        _ => None,
    });
    assert!(
        field.is_some_and(|r| r.min.y > 96. && r.max.y < 800.),
        "{field:?}"
    );
    run(&mut app, vec![Event::Text("Typed name".into())]);
    run(
        &mut app,
        vec![
            Event::PointerMoved(pos2(500., 500.)),
            Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0., 20.),
                modifiers: Modifiers::NONE,
            },
        ],
    );
    for _ in 0..80 {
        run(&mut app, vec![]);
        std::thread::sleep(Duration::from_millis(12));
    }
    assert!(app.naming.is_none());
    assert_eq!(app.lib.as_ref().unwrap().books[11].title, "Typed name");
    run(&mut app, vec![press(Key::Home, false)]);
    assert_eq!(app.selected, Some(ids[0]));
}

#[test]
fn rename_menu_cuts_copies_and_pastes() {
    use eframe::App as _;
    let mut frame = eframe::Frame::_new_kittest();
    for label in ["Cut", "Copy", "Paste"] {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        fs::write(&path, STORY).unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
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
            failed: None,
        });
        app.naming = Some((id, "Quiet Garden".into(), Instant::now(), false));
        let ctx = Context::default();
        let mut fonts = FontDefinitions::default();
        for name in ["Display", "Strong", "SemiBold", "Medium", "Icons"] {
            let family = fonts.families[&FontFamily::Proportional].clone();
            fonts.families.insert(FontFamily::Name(name.into()), family);
        }
        ctx.set_fonts(fonts);
        let mut copied = vec![];
        let mut pasted = 0;
        let mut target = pos2(100., 366.);
        for step in 0..12 {
            let events = match step {
                2 => vec![Event::PointerMoved(target)],
                3 | 4 => vec![Event::PointerButton {
                    pos: target,
                    button: PointerButton::Secondary,
                    pressed: step == 3,
                    modifiers: Modifiers::NONE,
                }],
                6 => vec![Event::PointerMoved(target)],
                7 | 8 => vec![Event::PointerButton {
                    pos: target,
                    button: PointerButton::Primary,
                    pressed: step == 7,
                    modifiers: Modifiers::NONE,
                }],
                9 if pasted == 1 => vec![Event::Paste("Evening".into())],
                _ => vec![],
            };
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                focused: true,
                events,
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
            for command in out.platform_output.commands {
                if let OutputCommand::CopyText(text) = command {
                    copied.push(text);
                }
            }
            for command in &out.viewport_output[&ViewportId::ROOT].commands {
                pasted += usize::from(*command == ViewportCommand::RequestPaste);
            }
            if step == 5 {
                target = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == label => {
                            Some(t.pos + t.galley.size() / 2.)
                        }
                        _ => None,
                    })
                    .unwrap();
            }
        }
        let text = app.naming.as_ref().unwrap().1.as_str();
        match label {
            "Cut" => assert!(copied == ["Quiet Garden"] && text.is_empty()),
            "Copy" => assert!(copied == ["Quiet Garden"] && text == "Quiet Garden"),
            _ => assert!(copied.is_empty() && text == "Evening", "{text}"),
        }
    }
}

#[test]
fn escape_and_double_clicks_do_one_thing_at_a_time() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    for n in 0..12 {
        let path = home.path().join("test.fb2");
        let story = STORY.replace("Quiet Garden", &format!("Book {n}"));
        fs::write(
            &path,
            story.replace("First", &"<p>Garden text and more words</p>".repeat(90)),
        )
        .unwrap();
        lib.import(&path).unwrap();
    }
    let id = lib.books[6].id;
    lib.update(id, Change::Position(900, -5., 0.45)).unwrap();
    let first = lib.books[1].id;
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
        failed: None,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display",
        "Strong",
        "SemiBold",
        "Medium",
        "Icons",
        "Regular",
        "Bold",
        "Italic",
        "BoldItalic",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let mut full = true;
    let mut run = |app: &mut App, full: bool, events: Vec<Event>| {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        input
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .fullscreen = Some(full);
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        out.viewport_output[&ViewportId::ROOT].commands.clone()
    };
    let click = |pos, button, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for state in ["rename", "menu", "shelf"] {
        run(&mut app, full, vec![]);
        if state == "rename" {
            app.naming = Some((first, "Book".into(), Instant::now(), false));
        } else if state == "menu" {
            let at = pos2(340., 200.);
            run(&mut app, full, vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                let press = click(at, PointerButton::Secondary, pressed);
                run(&mut app, full, vec![press]);
            }
        }
        for _ in 0..2 {
            run(&mut app, full, vec![]);
        }
        assert_eq!(Popup::is_any_open(&ctx), state == "menu");
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let commands = run(&mut app, full, vec![escape]);
        assert_eq!(
            commands.contains(&ViewportCommand::Fullscreen(false)),
            state == "shelf",
            "{state}"
        );
        run(&mut app, full, vec![]);
        assert!(app.naming.is_none() && !Popup::is_any_open(&ctx));
    }
    full = false;
    let book = pos2(326., 480.);
    let back = pos2(50., 24.);
    for at in [book, book, back, back] {
        run(&mut app, full, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let press = click(at, PointerButton::Primary, pressed);
            let commands = run(&mut app, full, vec![press]);
            assert!(!commands.contains(&ViewportCommand::Maximized(true)));
        }
        run(&mut app, full, vec![]);
        if at == book {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(10));
                run(&mut app, full, vec![]);
            }
            assert_eq!(app.reader.as_ref().unwrap().id, id);
        }
    }
    assert!(app.reader.is_none());
    let lib = app.lib.as_ref().unwrap();
    let anchor: i64 = lib
        .db
        .query_row("SELECT anchor FROM books WHERE id=?", [id], |r| r.get(0))
        .unwrap();
    assert!((800..=900).contains(&anchor), "{anchor}");
    app.error = "Something went wrong".into();
    run(&mut app, full, vec![]);
    for _ in 0..2 {
        run(&mut app, full, vec![Event::PointerMoved(book)]);
        for pressed in [true, false] {
            let press = click(book, PointerButton::Primary, pressed);
            run(&mut app, full, vec![press]);
        }
        app.error.clear();
    }
    assert!(app.reader.is_none());
    for _ in 0..52 {
        std::thread::sleep(Duration::from_millis(10));
        run(&mut app, full, vec![]);
    }
    let title = pos2(600., 20.);
    let mut commands = vec![];
    run(&mut app, full, vec![Event::PointerMoved(title)]);
    for pressed in [true, false, true, false] {
        let press = click(title, PointerButton::Primary, pressed);
        commands.extend(run(&mut app, full, vec![press]));
    }
    assert!(commands.contains(&ViewportCommand::Maximized(true)));
}

#[test]
fn rare_letters_have_glyphs_on_the_shelf() {
    use eframe::App as _;
    #[cfg(windows)]
    let installed = [
        ("C:/Windows/Fonts/YuGothR.ttc", "しずかな庭", "かな"),
        ("C:/Windows/Fonts/msyh.ttc", "宁静的花园", "宁静园"),
        ("C:/Windows/Fonts/malgun.ttf", "고요한 정원", "고요"),
        ("C:/Windows/Fonts/segoeui.ttf", "The ˈbʊk", "ˈʊ"),
        ("C:/Windows/Fonts/seguisym.ttf", "☞ Volume ①", "☞①"),
    ];
    #[cfg(target_os = "macos")]
    let installed = [
        (
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "宁静的花园",
            "宁静园",
        ),
        (
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            "고요한 정원",
            "고요",
        ),
        (
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "The ˈbʊk ①",
            "ˈʊ①",
        ),
    ];
    #[cfg(target_os = "linux")]
    let installed = [
        (
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "宁静的花园",
            "宁静园",
        ),
        (
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "The ˈbʊk",
            "ˈʊ",
        ),
    ];
    for (font, title, sample) in installed {
        if !std::path::Path::new(font).exists() {
            println!("{font} is not installed");
            continue;
        }
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        fs::write(&path, STORY.replace("Quiet Garden", title)).unwrap();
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
        for (name, bytes) in [
            (
                "Regular",
                include_bytes!("../fonts/OpenSans-Regular.ttf").as_slice(),
            ),
            (
                "Inter",
                include_bytes!(concat!(env!("OUT_DIR"), "/Inter-400.ttf")).as_slice(),
            ),
        ] {
            let data = FontData::from_static(bytes).into();
            fonts.font_data.insert(name.into(), data);
            let mut family = fonts.families[&FontFamily::Proportional].clone();
            family.insert(0, name.into());
            fonts.families.insert(FontFamily::Name(name.into()), family);
        }
        for name in ["Display", "Strong", "SemiBold", "Medium", "Icons"] {
            let family = fonts.families[&FontFamily::Name("Inter".into())].clone();
            fonts.families.insert(FontFamily::Name(name.into()), family);
        }
        let family = fonts.families[&FontFamily::Name("Inter".into())].clone();
        fonts.families.insert(FontFamily::Proportional, family);
        ctx.set_fonts(fonts);
        let mut frame = eframe::Frame::_new_kittest();
        for _ in 0..3 {
            let _ = ctx.run(RawInput::default(), |ctx| app.update(ctx, &mut frame));
        }
        for name in ["Strong", "SemiBold", "Medium", "Regular"] {
            let id = FontId::new(13., FontFamily::Name(name.into()));
            assert!(ctx.fonts(|f| f.has_glyphs(&id, sample)), "{name} {title}");
        }
        assert!(ctx.fonts(|f| f.has_glyphs(&FontId::proportional(13.), sample)));
    }
}

#[test]
fn books_rest_under_dialogs_and_menus() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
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
        failed: None,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Display", "Strong", "SemiBold", "Medium", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    for dialog in [false, true] {
        if dialog {
            app.dialog = Dialog::Delete(id, "Quiet Garden".into());
        }
        for _ in 0..30 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                events: vec![Event::PointerMoved(pos2(100., 200.))],
                focused: true,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| app.update(ctx, &mut frame));
            std::thread::sleep(Duration::from_millis(12));
        }
        assert_eq!(app.lifts.contains_key(&id), !dialog);
    }
}

#[test]
fn epub_text_keeps_its_shape() {
    let mut small = Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(30, 30)
        .write_to(&mut small, image::ImageFormat::Png)
        .unwrap();
    let small = small.into_inner();
    let drop = ".cap{font-size:2em}";
    let middle = "<p class=\"center\">text</p>";
    let plain = "<p>text</p>";
    for (css, body, expected) in [
        (
            "/* one */ .c{text-align:center}",
            "<p class='c'>text</p>",
            middle,
        ),
        (
            "@charset 'utf-8'; .c{text-align:center}",
            "<p class='c'>text</p>",
            middle,
        ),
        (
            "<!-- .c{text-align:center} -->",
            "<p class='c'>text</p>",
            middle,
        ),
        (
            ".b,.c{text-align:center} .c{margin:0}",
            "<p class='c'>text</p>",
            middle,
        ),
        (
            ".c{/* a:b; */text-align:center}",
            "<p class='c'>text</p>",
            middle,
        ),
        (
            "@media print{.a{color:red} .c{display:none}} .d{display:none}",
            "<p class='c'>text</p><p class='d'>hidden</p>",
            plain,
        ),
        (
            ".c{display:none} .c{display:block} .d{color:red .d{color:blue} .e{display:none}",
            "<p class='c'>text</p><p class='e'>hidden</p>",
            plain,
        ),
        (
            "",
            "<ol><li><p>one</p><p>more</p></li><li>\n <div>two</div></li><li>three</li></ol>",
            "<p class=\"item1\">1.&nbsp;&nbsp;one</p><p class=\"item1\">more</p><p class=\"item1\">2.&nbsp;&nbsp;two</p><p class=\"item1\">3.&nbsp;&nbsp;three</p>",
        ),
        (
            "",
            "<ul><li><h3>Head</h3></li><li></li><li><b>bold</b></li></ul>",
            "<p class=\"h3\">•&nbsp;&nbsp;Head</p><p class=\"item1\">•&nbsp;&nbsp;</p><p class=\"item1\">•&nbsp;&nbsp;<b>bold</b></p>",
        ),
        (
            drop,
            "<h2>Head</h2><p><span class='cap'>T</span>he story</p>",
            "<p class=\"h2\">Head</p><p>The story</p>",
        ),
        (
            drop,
            "<p><span class='cap'>CHAPTER</span> <span class='cap'>ONE</span></p>",
            "<p class=\"h2\">CHAPTER ONE</p>",
        ),
        (
            "",
            "<h2>Head</h2><p><q>Hi,</q> he said</p>",
            "<p class=\"h2\">Head</p><p>“Hi,” he said</p>",
        ),
        (
            "",
            "<h2>Head</h2><p><img src='s.png'/>he story</p>",
            "<p class=\"h2\">Head</p><p><img src=\"1\" width=\"30\" height=\"30\"/>he story</p>",
        ),
        (
            "",
            "<h2>Head</h2><p><br/>text</p>",
            "<p class=\"h2\">Head</p><p><br/>text</p>",
        ),
        (
            "",
            "<p><i>one </i> two</p><p>three<br/>\n   four</p>",
            "<p><i>one </i>two</p><p>three<br/>four</p>",
        ),
        (
            "",
            "<p>one<br/></p><p><br/></p><p>two</p><div><br/></div><p>three</p>",
            "<p>one</p><p class=\"gap\">&nbsp;</p><p>two</p><p class=\"gap\">&nbsp;</p><p>three</p>",
        ),
        (
            "",
            "<table/><table><tr><td>a</td><td><table><tr><td>b</td><td>c</td></tr></table></td><td>d</td></tr></table><p>text</p>",
            "<table border=\"1\" cellspacing=\"0\" cellpadding=\"10\"><tr><td><p class=\"cell\">a</p></td><td><p class=\"cell\">b</p><p class=\"cell\">c</p></td><td><p class=\"cell\">d</p></td></tr></table><p>text</p>",
        ),
        (
            "",
            "<p>te<math><annotation encoding='x'>hidden</annotation></math>xt</p>",
            plain,
        ),
        ("", "<p>te\u{fe0f}\u{ad}xt</p>", plain),
        ("", "<p>te<![CDATA[x]]>t</p>", plain),
        ("", "<p>text<![CDATA[></p>", plain),
        ("", "text<div hidden=''>gone", plain),
    ] {
        let mut zip = ZipWriter::new(Cursor::new(vec![]));
        let page = format!(
            "<html><head><title>x</title><style>{css}</style></head><body>{body}</body></html>"
        );
        for (file, data) in [
            (
                "META-INF/container.xml",
                b"<container><rootfile full-path='B/one.opf'/></container>".as_slice(),
            ),
            (
                "B/one.opf",
                b"<package><manifest><item id='a' href='a.xhtml'/></manifest><spine><itemref idref='a'/></spine></package>",
            ),
            ("B/a.xhtml", page.as_bytes()),
            ("B/s.png", &small),
        ] {
            zip.start_file(file, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let content = Publication::new(&bytes, "").unwrap().content;
        assert_eq!(content, expected, "{css} {body}");
    }
    let story = STORY.replace(
        "First",
        "First <style name='foreign'>kept</style> <![CDATA[>",
    );
    let content = Publication::new(story.as_bytes(), "").unwrap().content;
    assert!(content.contains("First kept &amp;"), "{content}");
    let story = STORY.replace("Quiet Garden", "Quiet <![CDATA[> Garden");
    let title = Publication::new(story.as_bytes(), "").unwrap().title;
    assert_eq!(title, "Quiet Garden");
}

#[test]
fn damaged_extras_never_block_readable_books() {
    let mut picture = Cursor::new(vec![]);
    let mut art = image::RgbImage::new(120, 160);
    for (x, y, p) in art.enumerate_pixels_mut() {
        *p = image::Rgb([(x * 7) as u8, (y * 13) as u8, (x ^ y) as u8]);
    }
    art.write_to(&mut picture, image::ImageFormat::Png).unwrap();
    let picture = picture.into_inner();
    let style = [b".c{text-align:center}".as_slice(), &picture].concat();
    let chapter = "<html><head><link href='style.CSS'/></head><body><p class='c'>Good chapter</p><img src='pic.png'/></body></html>";
    for (case, readable) in [
        ("intact", true),
        ("OEBPS/pic.png", true),
        ("OEBPS/style.css", true),
        ("two packages", true),
        ("unknown spine entry", true),
        ("empty chapter", true),
        ("OEBPS/a.xhtml", false),
        ("absent chapter", false),
    ] {
        let mut package = String::from(
            "<package><dc:title>Right</dc:title><manifest><item id='a' href='a.xhtml'/><item id='b' href='b.xhtml'/></manifest><spine><itemref idref='a'/></spine></package>",
        );
        let mut container = String::from("<container><rootfile full-path='OEBPS/one.opf'/>");
        match case {
            "two packages" => container.push_str("<rootfile full-path='OEBPS/two.opf'/>"),
            "unknown spine entry" => {
                package = package.replace("<spine>", "<spine><itemref idref='lost'/>")
            }
            "empty chapter" | "absent chapter" => {
                package = package.replace("<spine>", "<spine><itemref idref='b'/>")
            }
            _ => {}
        }
        let mut zip = ZipWriter::new(Cursor::new(vec![]));
        for (file, data) in [
            ("META-INF/container.xml", container.as_bytes()),
            ("OEBPS/one.opf", package.as_bytes()),
            (
                "OEBPS/two.opf",
                b"<package><dc:title>Wrong</dc:title></package>",
            ),
            ("OEBPS/style.css", &style),
            ("OEBPS/pic.png", &picture),
            ("OEBPS/a.xhtml", chapter.as_bytes()),
            ("OEBPS/b.xhtml", b""),
        ] {
            if case == "absent chapter" && file == "OEBPS/b.xhtml" {
                continue;
            }
            zip.start_file(file, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        let mut bytes = zip.finish().unwrap().into_inner();
        if case.starts_with("OEBPS") {
            let name = bytes
                .windows(case.len())
                .position(|w| w == case.as_bytes())
                .unwrap();
            for b in &mut bytes[name + case.len() + 20..name + case.len() + 40] {
                *b ^= 0x5a;
            }
        }
        let book = Publication::new(&bytes, "");
        assert_eq!(book.is_ok(), readable, "{case} {:?}", book.err());
        if let Ok(book) = book {
            assert_eq!(book.title, "Right", "{case}");
            assert!(book.content.contains("Good chapter"), "{case}");
            assert_eq!(book.pictures.is_empty(), case == "OEBPS/pic.png", "{case}");
            assert_eq!(
                book.content.contains("center"),
                case != "OEBPS/style.css",
                "{case}"
            );
        }
    }
}

#[test]
fn shared_stylesheet_is_read_once() {
    let style = format!("/*{}*/.c{{text-align:center}}", "x".repeat(8 << 20));
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    let mut manifest = String::new();
    let mut spine = String::new();
    for n in 0..70 {
        manifest += &format!("<item id='c{n}' href='c{n}.xhtml'/>");
        spine += &format!("<itemref idref='c{n}'/>");
        zip.start_file(format!("c{n}.xhtml"), SimpleFileOptions::default())
            .unwrap();
        write!(
            zip,
            "<html><head><link href='s.css'/></head><body><p class='c'>{n}</p></body></html>"
        )
        .unwrap();
    }
    for (file, text) in [
        (
            "META-INF/container.xml",
            "<container><rootfile full-path='one.opf'/></container>".to_owned(),
        ),
        (
            "one.opf",
            format!("<package><manifest>{manifest}</manifest><spine>{spine}</spine></package>"),
        ),
        ("s.css", style),
    ] {
        zip.start_file(file, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let content = Publication::new(&bytes, "").unwrap().content;
    assert_eq!(content.matches("<p class=\"center\">").count(), 70);
}

#[test]
fn wrapped_titles_align_every_line() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let long = "The strange case of a quiet garden beside the river and its ".repeat(2);
    fs::write(
        &path,
        STORY
            .replace("Chapter One", &format!("{long}dictionary"))
            .replace(
                "<p>First",
                &format!("<text-author>{long}author</text-author><p>First"),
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
    let mut frame = |events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, &mut lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        })
    };
    let out = frame(vec![]);
    let mut word = Pos2::ZERO;
    for end in ["dictionary", "author"] {
        let text = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().ends_with(end) => Some(t),
                _ => None,
            })
            .unwrap();
        let sides: Vec<_> = text
            .galley
            .rows
            .iter()
            .map(|r| {
                let last = r.glyphs.iter().rfind(|g| g.chr != ' ').unwrap();
                let left = text.pos.x + r.pos.x + r.glyphs[0].pos.x;
                (left, text.pos.x + r.pos.x + last.max_x())
            })
            .collect();
        assert!(sides.len() > 1, "{sides:?}");
        for (left, right) in &sides {
            if end == "author" {
                assert!((right - sides[0].1).abs() < 1.5, "{sides:?}");
            } else {
                assert!((left + right - 900.).abs() < 3., "{sides:?}");
                assert!(*left > 0.);
            }
        }
        if end == "dictionary" {
            let row = text.galley.rows.last().unwrap();
            let glyph = &row.glyphs[row.glyphs.len() - 5];
            word = text.pos + row.pos.to_vec2() + vec2(glyph.pos.x, row.size.y / 2.);
        }
    }
    frame(vec![Event::PointerMoved(word)]);
    for pressed in [true, false, true, false] {
        frame(vec![Event::PointerButton {
            pos: word,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    let copied = frame(vec![Event::Copy]).platform_output.commands;
    assert!(
        matches!(&copied[..], [OutputCommand::CopyText(s)] if s == "dictionary"),
        "{copied:?}"
    );
    frame(vec![Event::PointerMoved(word + vec2(1., 0.))]);
    assert_eq!(reader.dictionary.word, "dictionary");
}

#[test]
fn inline_pictures_and_symbols_keep_their_place() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut picture = Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(120, 30)
        .write_to(&mut picture, image::ImageFormat::Png)
        .unwrap();
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    let page = format!(
        "<p>before <img src='s.png'/> after</p>{}",
        (0..80)
            .map(|n| format!("<p>line {n}</p>"))
            .collect::<String>()
    );
    for (file, data) in [
        (
            "META-INF/container.xml",
            b"<container><rootfile full-path='one.opf'/></container>".as_slice(),
        ),
        (
            "one.opf",
            b"<package><manifest><item id='a' href='a.xhtml'/></manifest><spine><itemref idref='a'/></spine></package>",
        ),
        ("a.xhtml", page.as_bytes()),
        ("s.png", picture.get_ref()),
    ] {
        zip.start_file(file, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    let path = home.path().join("test.epub");
    fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let symbols = "well\u{2011}known 5\u{2012}7 a\u{97}b don\u{92}t \u{2764}\u{fe0f}!";
    for stage in ["picture", "symbols"] {
        if stage == "symbols" {
            let content = lib
                .db
                .query_row("SELECT content FROM books", [], |r| r.get::<_, String>(0));
            let content = content.unwrap().replace("after", symbols);
            lib.db
                .execute("UPDATE books SET content=?", [content])
                .unwrap();
        }
        let first = "before X ".len()
            + if stage == "symbols" {
                symbols.encode_utf16().count()
            } else {
                5
            }
            + 1;
        let anchor = first
            + (0..40)
                .map(|n| format!("line {n}").len() + 1)
                .sum::<usize>();
        for position in [0, anchor] {
            lib.update(id, Change::Position(position, 0., 0.)).unwrap();
            let mut reader = Reader::open(&mut lib, id).unwrap();
            let mut shapes = vec![];
            for _ in 0..2 {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
                    ..Default::default()
                };
                shapes = ctx
                    .run(input, |ctx| {
                        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            reader
                                .show(ui, &mut lib, &mut Appearance::default(), true, false, false)
                                .unwrap();
                        });
                    })
                    .shapes;
            }
            if position > 0 {
                let top = shapes.iter().find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text().starts_with("line") && t.pos.y > -1. => {
                        Some(t.galley.text())
                    }
                    _ => None,
                });
                assert_eq!(top, Some("line 40"), "{stage}");
                continue;
            }
            let picture = shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Mesh(m) if m.texture_id != TextureId::default() => Some(m.calc_bounds()),
                    _ => None,
                })
                .unwrap();
            let text = shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text().starts_with("before") => Some(t),
                    _ => None,
                })
                .unwrap();
            assert_eq!(picture.width(), 120.);
            for (n, glyph) in text.galley.rows[0].glyphs.iter().enumerate() {
                if !glyph.uv_rect.is_nothing() {
                    let left = text.pos.x + glyph.pos.x;
                    assert!(
                        if n < 7 {
                            left + glyph.advance_width <= picture.left() + 1.
                        } else {
                            left >= picture.right() - 1. || glyph.advance_width < 2.
                        },
                        "{:?} {left} {picture:?}",
                        glyph.chr
                    );
                }
            }
            if stage == "symbols" {
                assert!(
                    text.galley
                        .text()
                        .ends_with(" well-known 5–7 a—b don’t \u{2764}\u{2060}!"),
                    "{:?}",
                    text.galley.text()
                );
            }
        }
    }
}

#[test]
fn update_waits_until_this_platform_has_its_package() {
    let package = if cfg!(target_os = "macos") {
        "HoverLibrary-macOS.zip"
    } else if cfg!(target_os = "linux") {
        "HoverLibrary-Linux-x86_64.zip"
    } else {
        "HoverLibrary-Windows-Portable.zip"
    };
    let signature = format!("{package}.sig");
    for (names, ready) in [
        (vec!["HoverLibrary-Windows-Setup.exe"], false),
        (vec![package], false),
        (vec![signature.as_str()], false),
        (vec![signature.as_str(), package], true),
    ] {
        let home = tempdir().unwrap();
        let assets: Vec<_> = names
            .iter()
            .map(|name| serde_json::json!({"name": name}))
            .collect();
        let body = serde_json::json!({"tag_name":"v999.0.0","draft":false,"prerelease":false,"assets":assets});
        let check = UpdateCheck::check(home.path(), || Ok(body.to_string()));
        assert!(check.failed.is_none(), "{names:?}");
        assert_eq!(check.available.is_some(), ready, "{names:?}");
        let offline = UpdateCheck::check(home.path(), || Err("No internet"));
        assert_eq!(offline.available.is_some(), ready, "{names:?}");
    }
}

#[cfg(windows)]
#[test]
fn windows_build_needs_no_extra_runtime() {
    let bytes = fs::read(env::current_exe().unwrap()).unwrap();
    for name in ["vcruntime140", "msvcp140", "api-ms-win-crt"] {
        for name in [name.to_owned(), name.to_ascii_uppercase()] {
            let import = format!("{name}{}", if name.contains('-') { "-" } else { ".dll" });
            assert!(
                !bytes.windows(import.len()).any(|w| w == import.as_bytes()),
                "{import}"
            );
        }
    }
}

#[cfg(windows)]
#[test]
fn start_menu_shortcut_works_in_any_folder() {
    use std::{
        ffi::OsString,
        os::windows::{
            ffi::{OsStrExt, OsStringExt},
            process::CommandExt,
        },
        process::Command,
    };
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let source = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("packaging/Start Menu Shortcut.cmd"),
    )
    .unwrap();
    let programs = "[Environment]::GetFolderPath('Programs')";
    assert!(source.contains(programs) && source.is_ascii());
    assert_eq!(source.matches('\n').count(), source.matches("\r\n").count());
    let source = source.replace(programs, "$env:HL_TEST_DIR");
    let home = tempdir().unwrap();
    let full = fs::canonicalize(home.path()).unwrap();
    let temp = PathBuf::from(full.to_str().unwrap().trim_start_matches(r"\\?\"));
    std::thread::scope(|scope| {
        for name in ["HoverLibrary", "Bob's & Co 100% (1)", "Әйгерім 日本"] {
            let (source, temp) = (&source, &temp);
            scope.spawn(move || {
                let menu = temp.join(format!("menu {name}"));
                fs::create_dir(&menu).unwrap();
                let link = menu.join("HoverLibrary Portable.lnk");
                for copy in ["first", "second"] {
                    let folder = temp.join(format!("{name} {copy}"));
                    fs::create_dir(&folder).unwrap();
                    fs::write(folder.join("Start Menu Shortcut.cmd"), source).unwrap();
                    let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
                    let mut short = [0u16; 1024];
                    let length =
                        unsafe { GetShortPathNameW(wide.as_ptr(), short.as_mut_ptr(), 1024) };
                    assert!((1..1024).contains(&length), "{name}");
                    let short = PathBuf::from(OsString::from_wide(&short[..length as usize]));
                    let run = |start: &PathBuf, action: &str| {
                        Command::new(start.join("Start Menu Shortcut.cmd"))
                            .arg(action)
                            .env("HL_TEST_DIR", &menu)
                            .creation_flags(0x0800_0000)
                            .output()
                            .unwrap()
                    };
                    if copy == "second" {
                        for start in [&folder, &short] {
                            let done = run(start, "R");
                            assert!(
                                !done.status.success() && link.exists(),
                                "{start:?} {done:?}"
                            );
                        }
                        continue;
                    }
                    let done = run(&folder, "A");
                    assert!(!done.status.success() && !link.exists(), "{name} {done:?}");
                    let exe = folder.join("HoverLibrary.exe");
                    fs::write(&exe, "app").unwrap();
                    let target: Vec<u8> = exe
                        .as_os_str()
                        .encode_wide()
                        .flat_map(u16::to_le_bytes)
                        .collect();
                    for (add, remove) in [
                        (&folder, &folder),
                        (&short, &short),
                        (&folder, &short),
                        (&short, &folder),
                    ] {
                        let done = run(add, "A");
                        assert!(done.status.success(), "{add:?} {done:?}");
                        let saved = fs::read(&link).unwrap();
                        assert!(saved.windows(target.len()).any(|w| w == target), "{add:?}");
                        let done = run(remove, "R");
                        assert!(
                            done.status.success() && !link.exists(),
                            "{remove:?} {done:?}"
                        );
                    }
                    let done = run(&short, "A");
                    assert!(done.status.success() && link.exists(), "{name} {done:?}");
                }
            });
        }
    });
}

#[test]
fn release_files_keep_one_name_everywhere() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let setup = "HoverLibrary-Windows-Setup.exe";
    let portable = "HoverLibrary-Windows-Portable.zip";
    let mac = "HoverLibrary-macOS.zip";
    let linux = "HoverLibrary-Linux-x86_64.zip";
    let names = regex::Regex::new(r"HoverLibrary-[\w-]+(?:\.zip|\.exe)").unwrap();
    for (file, expected) in [
        (
            ".github/workflows/release.yml",
            vec![setup, portable, mac, linux],
        ),
        ("packaging/sign.ps1", vec![setup, portable, mac, linux]),
        ("packaging/README.md", vec![setup, portable, mac, linux]),
        ("README.md", vec![setup, portable, mac, linux]),
        ("packaging/build.ps1", vec![portable]),
        ("packaging/test.ps1", vec![setup, portable]),
        ("packaging/linux.sh", vec![linux]),
        ("packaging/macos.sh", vec![mac]),
    ] {
        let text = fs::read_to_string(root.join(file)).unwrap();
        let mut found: Vec<_> = names.find_iter(&text).map(|m| m.as_str()).collect();
        found.sort();
        found.dedup();
        let mut expected = expected;
        expected.sort();
        assert_eq!(found, expected, "{file}");
    }
    let installer = fs::read_to_string(root.join("packaging/HoverLibrary.iss")).unwrap();
    let base = setup.trim_end_matches(".exe");
    assert!(
        installer
            .lines()
            .any(|l| l.trim_end() == format!("OutputBaseFilename={base}"))
    );
    assert!(installer.contains(r#"Type: files; Name: "{app}\.hoverlibrary-*.old""#));
}

#[test]
fn windows_setup_always_installs_for_all_users() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let installer = fs::read_to_string(root.join("packaging/HoverLibrary.iss")).unwrap();
    let lines: Vec<_> = installer.lines().map(str::trim).collect();
    for setting in [
        "PrivilegesRequired=admin",
        r"DefaultDirName={autopf64}\HoverLibrary",
        "DisableDirPage=no",
    ] {
        assert!(lines.contains(&setting), "{setting}");
    }
    assert!(!installer.contains("PrivilegesRequiredOverridesAllowed"));
    let code = installer.split_once("function PrepareToInstall").unwrap().1;
    assert!(code.contains(r"RegQueryStringValue(HKCU, "));
    assert!(code.contains("ExecAsOriginalUser(Earlier, "));
    assert!(!code.contains(" Exec("));
    let checks = fs::read_to_string(root.join("packaging/test.ps1")).unwrap();
    assert!(checks.contains("New-Item $key -Force"));
}

#[test]
fn release_workflow_builds_and_publishes_every_platform() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    let mut values: Vec<(String, String)> = vec![];
    let mut stack: Vec<(usize, String)> = vec![];
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let mut rest = line.trim_start();
        let mut indent = line.len() - rest.len();
        if rest.is_empty() || rest.starts_with('#') {
            continue;
        }
        if let Some(item) = rest.strip_prefix("- ") {
            while stack.last().is_some_and(|(n, _)| *n > indent) {
                stack.pop();
            }
            let index = match stack.last() {
                Some((n, key)) if *n == indent => key.parse::<usize>().map_or(0, |n| n + 1),
                _ => 0,
            };
            if index > 0 {
                stack.pop();
            }
            stack.push((indent, index.to_string()));
            rest = item;
            indent += 2;
        }
        let (key, value) = rest.split_once(':').unwrap_or((rest, ""));
        while stack.last().is_some_and(|(n, _)| *n >= indent) {
            stack.pop();
        }
        stack.push((indent, key.trim().to_owned()));
        let mut value = value.trim().trim_matches('"').to_owned();
        if value == "|" {
            value.clear();
            while let Some(line) =
                lines.next_if(|l| l.trim().is_empty() || l.len() - l.trim_start().len() > indent)
            {
                value += line.trim();
                value.push('\n');
            }
        }
        let path: Vec<_> = stack.iter().map(|(_, key)| key.as_str()).collect();
        values.push((path.join("/"), value));
    }
    let get = |path: &str| {
        values
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(get("on/push/branches"), Some("[master]"));
    assert_eq!(get("on/push/tags"), Some("['v*']"));
    assert_eq!(get("on/pull_request/branches"), Some("[master]"));
    assert_eq!(get("on/workflow_dispatch"), Some(""));
    assert_eq!(get("permissions/contents"), Some("read"));
    assert!(
        !values
            .iter()
            .any(|(p, _)| p.starts_with("permissions/") && p != "permissions/contents")
    );
    let needs = get("jobs/publish/needs").unwrap();
    for (job, runner) in [
        ("windows", "windows-"),
        ("macos", "${{ matrix.os }}"),
        ("linux", "ubuntu-"),
    ] {
        for key in ["if", "needs", "permissions"] {
            assert_eq!(get(&format!("jobs/{job}/{key}")), None, "{job} {key}");
        }
        let runs = get(&format!("jobs/{job}/runs-on")).unwrap();
        assert!(runs.starts_with(runner), "{job} {runs}");
        assert!(needs.contains(job), "{needs}");
        assert!(values.iter().any(|(p, v)| {
            p.starts_with(&format!("jobs/{job}/steps/"))
                && p.ends_with("/uses")
                && v.starts_with("actions/upload-artifact@")
        }));
    }
    let macs: Vec<_> = values
        .iter()
        .filter(|(p, _)| p.starts_with("jobs/macos/strategy/matrix/include/") && p.ends_with("/os"))
        .map(|(_, v)| v.as_str())
        .collect();
    assert!(macs.iter().any(|os| os.ends_with("-intel")), "{macs:?}");
    assert!(
        macs.iter()
            .any(|os| os.starts_with("macos-") && !os.ends_with("-intel")),
        "{macs:?}"
    );
    let gate: Vec<_> = get("jobs/publish/if").unwrap().split(" && ").collect();
    for rule in [
        "needs.windows.result == 'success'",
        "github.event_name == 'push'",
        "github.ref_type == 'tag'",
        "startsWith(github.ref_name, 'v')",
    ] {
        assert!(gate.contains(&rule), "{rule}");
    }
    assert!(!text.contains("python"));
    #[cfg(target_os = "linux")]
    {
        use std::process::Command;
        let script = values
            .iter()
            .find(|(p, v)| p.starts_with("jobs/publish/") && v.contains("gh release create"))
            .map(|(_, v)| v)
            .unwrap();
        let files = [
            "HoverLibrary-Windows-Setup.exe",
            "HoverLibrary-Windows-Portable.zip",
            "HoverLibrary-macOS.zip",
            "HoverLibrary-Linux-x86_64.zip",
        ];
        for (built, online, sent) in [
            (4, None, vec![0, 1, 2, 3]),
            (2, None, vec![0, 1]),
            (4, Some(vec![0, 1, 3]), vec![2]),
            (4, Some(vec![0, 1, 2, 3]), vec![]),
        ] {
            let dir = tempdir().unwrap();
            fs::create_dir(dir.path().join("dist")).unwrap();
            for file in &files[..built] {
                fs::write(dir.path().join("dist").join(file), "").unwrap();
                fs::write(dir.path().join("dist").join(format!("{file}.sig")), "").unwrap();
            }
            let fake = if let Some(online) = &online {
                let names: String = online
                    .iter()
                    .map(|n| format!("{0}\\n{0}.sig\\n", files[*n]))
                    .collect();
                format!("printf '{names}'")
            } else {
                "return 1".to_owned()
            };
            let full = format!(
                "gh() {{\nif [[ \"$2\" = view ]]; then\n{fake}\nelse\nprintf '%s\\n' \"$@\" >> ../sent\nfi\n}}\n{script}"
            );
            let done = Command::new("bash")
                .args(["--noprofile", "--norc", "-eo", "pipefail", "-c", &full])
                .current_dir(dir.path())
                .env("GITHUB_REF_NAME", "v9.9.9")
                .env("GH_REPO", "owner/app")
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
            let calls = fs::read_to_string(dir.path().join("sent")).unwrap_or_default();
            for (n, file) in files.iter().enumerate() {
                let count = calls
                    .lines()
                    .filter(|l| l == file || *l == format!("{file}.sig"))
                    .count();
                assert_eq!(
                    count,
                    if sent.contains(&n) { 2 } else { 0 },
                    "{file} {calls}"
                );
            }
            assert_eq!(
                calls.contains("create\nv9.9.9"),
                online.is_none(),
                "{calls}"
            );
            assert_eq!(calls.contains("--clobber"), sent == [2], "{calls}");
            if online.is_none() {
                let notes = calls.split("--notes\n").nth(1).unwrap();
                assert!(notes.starts_with("**Windows 10 and 11:** [HoverLibrary-Windows-Setup.exe](https://github.com/owner/app/releases/download/v9.9.9/HoverLibrary-Windows-Setup.exe)"), "{notes}");
                assert_eq!(notes.contains("macOS"), built == 4);
            }
        }
    }
}

#[test]
fn windows_icon_fills_the_mac_icon_set() {
    let ico = include_bytes!("../icon.ico");
    let temp = tempdir().unwrap();
    let out = env::var_os("HOVERLIBRARY_ICONSET").map_or(temp.path().into(), PathBuf::from);
    let mut images = HashMap::new();
    for entry in ico[6..].chunks(16).take(usize::from(ico[4])) {
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        let width = if entry[0] == 0 {
            256
        } else {
            u32::from(entry[0])
        };
        images.insert(width, &ico[offset..offset + size]);
    }
    for size in [16, 32, 128, 256, 512] {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            let pixels = size * scale;
            let path = out.join(format!("icon_{size}x{size}{suffix}.png"));
            if pixels > 256 {
                image::load_from_memory(images[&256])
                    .unwrap()
                    .resize_exact(pixels, pixels, image::imageops::FilterType::Lanczos3)
                    .save(&path)
                    .unwrap();
            } else {
                fs::write(&path, images[&pixels]).unwrap();
            }
            let saved = image::ImageReader::open(&path).unwrap();
            assert_eq!(saved.format(), Some(image::ImageFormat::Png));
            assert_eq!(saved.into_dimensions().unwrap(), (pixels, pixels));
        }
    }
}

#[test]
fn footnote_marks_never_hide_a_word_from_the_dictionary() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let text = "A quiet<sup>12</sup> garden<a type='note'>[3]</a> of H<sub>2</sub>O and room4";
    fs::write(&path, STORY.replace("First", text)).unwrap();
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
    let mut frame = |pointer: Pos2| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            focused: true,
            events: vec![Event::PointerMoved(pointer)],
            ..Default::default()
        };
        let shapes = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, &mut lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        });
        (shapes.shapes, reader.dictionary.word.clone())
    };
    let shapes = frame(pos2(1., 1.)).0;
    let line = shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with("A quiet12 garden[3]") => Some(t),
            _ => None,
        })
        .unwrap();
    let row = &line.galley.rows[0];
    for (at, share, expected) in [
        (3, 0.5, "quiet"),
        (6, 0.9, "quiet"),
        (7, 0.6, ""),
        (12, 0.5, "garden"),
        (17, 0.5, ""),
        (23, 0.5, ""),
        (28, 0.5, "and"),
        (33, 0.5, ""),
    ] {
        let glyph = &row.glyphs[at];
        let x = glyph.pos.x + glyph.advance_width * share;
        let (_, word) = frame(line.pos + row.pos.to_vec2() + vec2(x, row.size.y / 2.));
        assert_eq!(word, expected, "{at} {:?}", glyph.chr);
    }
}
