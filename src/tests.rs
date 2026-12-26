use super::*;
use crate::{import::Publication, library::Passage};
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
        let numbers = output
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
            .collect::<Vec<_>>();
        let delay = output.viewport_output[&ViewportId::ROOT].repaint_delay;
        (numbers, delay > Duration::from_secs(1))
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
    while !frame(&mut reader, &mut lib, None).1 {
        assert!(began.elapsed() < Duration::from_secs(30));
    }
    let (anchor, shift) = stored(&lib);
    assert!(anchor > 0);
    assert_eq!(shift, -5.);
    for key in [Key::PageDown, Key::PageDown, Key::PageDown, Key::PageUp] {
        let (previous, _) = frame(&mut reader, &mut lib, None);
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
        while !frame(&mut reader, &mut lib, None).1 {
            assert!(began.elapsed() < Duration::from_secs(30));
        }
        let (anchor, shift) = stored(&lib);
        let (current, _) = frame(&mut reader, &mut lib, None);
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
    let began = Instant::now();
    frame(&mut reader, &mut lib, vec![Event::PointerMoved(point)]);
    assert_eq!(reader.dictionary.word, "The");
    assert!(reader.dictionary.result.is_none());
    let deadline = reader.dictionary.deadline.unwrap();
    assert!(deadline >= began + Duration::from_millis(350));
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
        *reader.dictionary.deadline.as_mut().unwrap() += Duration::from_secs(60);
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
fn only_the_very_first_launch_opens_maximized() {
    let root = tempdir().unwrap();
    let home = root.path().join("HoverLibrary");
    let path = home.join("window.txt");
    let usual = vec2(1180., 800.);
    let own = vec2(900., 700.);
    for _ in 0..2 {
        let start = Placement::new(&home, None, true);
        assert_eq!((start.mode, start.size), ("zoomed", usual));
        assert_eq!(fs::read_to_string(&path).unwrap(), "zoomed 1180 800");
    }
    for (saved, mode, size) in [
        ("normal 900 700", "normal", own),
        ("zoomed 900 700", "zoomed", own),
        ("full 900 700", "full", own),
        ("full-zoomed 900 700", "full-zoomed", own),
        ("normal 159.1875 27.1875", "normal", usual),
        ("normal NaN inf", "normal", vec2(1180., 3000.)),
        ("normal 99999 -5", "normal", vec2(5000., 800.)),
        ("normal ", "normal", usual),
    ] {
        fs::write(&path, saved).unwrap();
        for first in [true, false] {
            let start = Placement::new(&home, None, first);
            assert_eq!((start.mode, start.size), (mode, size), "{saved}");
            assert_eq!(fs::read_to_string(&path).unwrap(), saved);
        }
    }
    let shelf = tempdir().unwrap();
    let lib = Library::open(&home, shelf.path(), None, false).unwrap();
    for (state, mode, size) in [
        (vec![], "normal", usual),
        (vec![("mode", "zoomed")], "zoomed", usual),
        (
            vec![
                ("mode", "normal"),
                ("rust_width", "900.0"),
                ("rust_height", "700.0"),
            ],
            "normal",
            own,
        ),
        (vec![("mode", "full")], "full", own),
        (
            vec![
                ("mode", "normal"),
                ("rust_width", "159.1875"),
                ("rust_height", "27.1875"),
            ],
            "normal",
            usual,
        ),
    ] {
        for (key, value) in state {
            lib.db
                .execute("REPLACE INTO state VALUES(?,?)", [key, value])
                .unwrap();
        }
        for damaged in [None, Some(""), Some("zoomed"), Some("damaged 900 700")] {
            let _ = fs::remove_file(&path);
            if let Some(text) = damaged {
                fs::write(&path, text).unwrap();
            }
            let start = Placement::new(&home, Some(&lib), false);
            assert_eq!((start.mode, start.size), (mode, size), "{damaged:?}");
            let text = format!("{mode} {} {}", size.x, size.y);
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
    }
}

#[test]
fn a_missing_library_never_costs_the_saved_window() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let shelf = tempdir().unwrap();
    let path = home.path().join("window.txt");
    let lib = Library::open(home.path(), shelf.path(), None, false).unwrap();
    lib.db
        .execute("REPLACE INTO state VALUES('mode','zoomed')", [])
        .unwrap();
    let mut app = App::new(
        home.path().into(),
        None,
        Appearance::default(),
        Dialog::Folder,
        String::new(),
    );
    app.placement = Placement::new(home.path(), None, false);
    assert_eq!(app.placement.mode, "normal");
    app.on_exit(None);
    assert!(!path.exists());
    let start = Placement::new(home.path(), Some(&lib), false);
    assert_eq!(start.mode, "zoomed");
    assert_eq!(fs::read_to_string(&path).unwrap(), "zoomed 1180 800");
}

#[test]
fn full_screen_returns_after_a_restart_and_leaves_to_the_same_window() {
    use eframe::App as _;
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Display", "Strong", "SemiBold", "Medium", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut native = eframe::Frame::_new_kittest();
    let own = (false, vec2(900., 700.));
    let late = (false, vec2(2048., 1152.));
    let whole = (true, vec2(2048., 1152.));
    for (window, covered, zoomed) in [
        ("normal 900 700", "full 900 700", false),
        ("zoomed 900 700", "full-zoomed 900 700", true),
    ] {
        if cfg!(target_os = "macos") && zoomed {
            continue;
        }
        let home = tempdir().unwrap();
        let path = home.path().join("window.txt");
        fs::write(&path, window).unwrap();
        for (start, frames) in [
            (window, &[own, own, whole, whole][..]),
            (covered, &[own, whole, whole, late, own]),
            (window, &[own, own, whole, late, own]),
            (window, &[own]),
        ] {
            assert_eq!(fs::read_to_string(&path).unwrap(), start);
            let mut app = App::new(
                home.path().into(),
                None,
                Appearance::default(),
                Dialog::Folder,
                String::new(),
            );
            app.placement = Placement::new(home.path(), None, false);
            app.updates = Some(UpdateCheck {
                available: None,
                failed: None,
            });
            for (step, (full, size)) in frames.iter().copied().enumerate() {
                let mut input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    focused: true,
                    ..Default::default()
                };
                let view = input.viewports.entry(ViewportId::ROOT).or_default();
                view.maximized = Some(zoomed);
                view.fullscreen = Some(full);
                let out = ctx.run(input, |ctx| app.update(ctx, &mut native));
                let commands = &out.viewport_output[&ViewportId::ROOT].commands;
                assert_eq!(
                    commands.contains(&ViewportCommand::Fullscreen(true)),
                    cfg!(windows) && step == 0 && start == covered,
                    "{start} {step}"
                );
                assert_eq!(
                    commands.contains(&ViewportCommand::Maximized(true)),
                    cfg!(target_os = "linux") && step == 0 && zoomed,
                    "{start} {step}"
                );
                let expected = match (step, full) {
                    (0, _) => start,
                    (_, true) => covered,
                    _ => window,
                };
                let text = fs::read_to_string(&path).unwrap();
                assert_eq!(text, expected, "{start} {step}");
                app.placement.at -= Duration::from_secs(1);
            }
            app.on_exit(None);
        }
    }
}

#[test]
fn a_new_window_size_is_saved_even_when_nothing_else_moves() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let path = home.path().join("window.txt");
    fs::write(&path, "normal 900 700").unwrap();
    let mut app = App::new(
        home.path().into(),
        None,
        Appearance::default(),
        Dialog::Folder,
        String::new(),
    );
    app.placement = Placement::new(home.path(), None, false);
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
    let mut native = eframe::Frame::_new_kittest();
    let start = Instant::now();
    for (size, saved) in [
        (vec2(900., 700.), "normal 900 700"),
        (vec2(1000., 750.), "normal 1000 750"),
    ] {
        let began = Instant::now();
        loop {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                time: Some(start.elapsed().as_secs_f64()),
                focused: true,
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| app.update(ctx, &mut native));
            let rest = out.viewport_output[&ViewportId::ROOT].repaint_delay;
            if rest > Duration::from_secs(1) {
                break;
            }
            assert!(began.elapsed() < Duration::from_secs(30), "{rest:?}");
            std::thread::sleep(rest);
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    }
}

#[test]
fn window_reopens_the_way_it_was_left_on_every_way_out() {
    use eframe::App as _;
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Display", "Strong", "SemiBold", "Medium", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let [tiny, own, large] = [
        vec2(159.1875, 27.1875),
        vec2(900., 700.),
        vec2(2048., 1104.),
    ];
    for (before, [maximized, minimized, full], size, shutdown, closed) in [
        ("zoomed 1180 800", [true, false, false], large, None, None),
        ("zoomed 1180 800", [false, true, false], tiny, None, None),
        ("normal 1000 750", [false, true, false], tiny, None, None),
        ("full 1000 750", [false, true, true], tiny, None, None),
        (
            "zoomed 1180 800",
            [false, false, false],
            own,
            Some("normal 1180 800"),
            Some("normal 900 700"),
        ),
        (
            "normal 1000 750",
            [false, false, false],
            own,
            None,
            Some("normal 900 700"),
        ),
        (
            "normal 1000 750",
            [true, false, false],
            large,
            Some("zoomed 1000 750"),
            Some("zoomed 1000 750"),
        ),
        (
            "normal 1000 750",
            [false, false, true],
            large,
            Some("full 1000 750"),
            Some("full 1000 750"),
        ),
    ] {
        if cfg!(target_os = "macos") && (maximized || minimized) {
            continue;
        }
        for (rested, shelf) in [
            (false, None),
            (true, None),
            (false, Some(tempdir().unwrap())),
            (true, Some(tempdir().unwrap())),
        ] {
            let home = tempdir().unwrap();
            let path = home.path().join("window.txt");
            fs::write(&path, before).unwrap();
            let lib = shelf
                .as_ref()
                .map(|dir| Library::open(home.path(), dir.path(), None, false).unwrap());
            let dialog = if lib.is_some() {
                Dialog::None
            } else {
                Dialog::Folder
            };
            let placement = Placement::new(home.path(), lib.as_ref(), lib.is_none());
            let mut app = App::new(
                home.path().into(),
                lib,
                Appearance::default(),
                dialog,
                String::new(),
            );
            app.placement = placement;
            app.placement.starting = false;
            app.updates = Some(UpdateCheck {
                available: None,
                failed: None,
            });
            for step in 0..if rested { 3 } else { 1 } {
                let mut input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    focused: true,
                    ..Default::default()
                };
                let window = input.viewports.entry(ViewportId::ROOT).or_default();
                window.maximized = Some(maximized);
                window.minimized = Some(minimized);
                window.fullscreen = Some(full);
                if step == 2 {
                    window.events.push(ViewportEvent::Close);
                }
                let _ = ctx.run(input, |ctx| app.update(ctx, &mut frame));
                let expected = if step == 0 { shutdown } else { closed };
                let text = fs::read_to_string(&path).unwrap();
                assert_eq!(text, expected.unwrap_or(before), "{size:?} {step}");
                app.placement.at -= Duration::from_secs(1);
            }
            app.on_exit(None);
            let text = fs::read_to_string(&path).unwrap();
            assert_eq!(text, closed.unwrap_or(before), "{before} {size:?}");
            let next = Placement::new(home.path(), None, true);
            assert_eq!(
                format!("{} {} {}", next.mode, next.size.x, next.size.y),
                text
            );
        }
    }
}

#[cfg(windows)]
#[test]
fn a_maximized_launch_keeps_the_window_hidden_until_it_is_painted() {
    unsafe {
        let window = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("Static"),
            ptr::null(),
            WS_OVERLAPPEDWINDOW,
            40,
            40,
            600,
            400,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        );
        assert!(!window.is_null());
        SetWindowSubclass(window, Some(caption), 1, 1);
        ShowWindow(window, SW_MAXIMIZE);
        let state = (IsZoomed(window) != 0, IsWindowVisible(window) != 0);
        SetWindowSubclass(window, Some(caption), 1, 0);
        let mut place = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        GetWindowPlacement(window, &mut place);
        DestroyWindow(window);
        assert_eq!(state, (true, false));
        let own = place.rcNormalPosition;
        assert_eq!((own.right - own.left, own.bottom - own.top), (600, 400));
        for (hidden, flags) in [(1, SWP_NOACTIVATE), (0, SWP_SHOWWINDOW)] {
            let mut place = WINDOWPOS {
                flags: SWP_SHOWWINDOW,
                ..Default::default()
            };
            let place_at = ptr::from_mut(&mut place) as isize;
            caption(
                ptr::null_mut(),
                WM_WINDOWPOSCHANGING,
                0,
                place_at,
                1,
                hidden,
            );
            assert_eq!(place.flags, flags);
        }
    }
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
    #[cfg(windows)]
    static SHOWN: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(vec![]);
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn SetWinEventHook(
                first: u32,
                last: u32,
                module: HANDLE,
                call: unsafe extern "system" fn(HANDLE, u32, HWND, i32, i32, u32, u32),
                process: u32,
                thread: u32,
                flags: u32,
            ) -> HANDLE;
        }
        unsafe extern "system" fn shown(
            _: HANDLE,
            _: u32,
            window: HWND,
            object: i32,
            _: i32,
            _: u32,
            time: u32,
        ) {
            let mut title = [0; 64];
            let length = unsafe { GetWindowTextW(window, title.as_mut_ptr(), 64) } as usize;
            let title = String::from_utf16_lossy(&title[..length]);
            if object == 0 && title == "HoverLibrary Rust Trial" {
                SHOWN.lock().unwrap().push(time);
            }
        }
        let (ready, hooked) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let event = EVENT_OBJECT_SHOW;
            let hook = SetWinEventHook(event, event, ptr::null_mut(), shown, 0, 0, 0);
            ready.send(!hook.is_null()).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {}
        });
        assert!(hooked.recv().unwrap());
    }
    let screens = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/screenshots");
    fs::create_dir_all(&screens).unwrap();
    let temp = tempdir().unwrap();
    let home = temp.path();
    let library = home.join("library");
    fs::create_dir(&library).unwrap();
    let mut captures = std::collections::HashSet::new();
    let phases = if cfg!(windows) {
        &["setup", "reader", "shelf", "notes", "edit", "motion"][..]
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
            if cfg!(unix) {
                let path = home.join("window.txt");
                let text = fs::read_to_string(&path).unwrap();
                println!("Window after the first launch: {text}");
                fs::write(path, "normal 1180 800").unwrap();
            }
        }
        if phase == "shelf" {
            fs::rename(home.join("trial.fb2"), home.join("original.fb2")).unwrap();
        }
        if phase == "motion" {
            fs::rename(home.join("original.fb2"), home.join("trial.fb2")).unwrap();
            fs::remove_file(home.join("smoke")).unwrap();
            fs::write(home.join("frames"), "").unwrap();
        } else {
            fs::write(home.join("smoke"), "").unwrap();
        }
        if phase == "notes" {
            fs::remove_file(home.join("probe")).unwrap();
        }
        if phase == "notes" || phase == "motion" {
            let mut lib = Library::open(home, &library, None, true).unwrap();
            let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
            let list = (0..if phase == "notes" { 1 } else { 100 })
                .map(|n| Passage {
                    start: 16 + 63 * n,
                    stop: 73 + 63 * n,
                    words: "quiet garden was full of flowers and trees in the morning".into(),
                    thoughts: vec![(today - 40, "I walked past it.".into())],
                    kept: today - 40,
                    seen: 0,
                    resting: false,
                })
                .collect();
            lib.update(1, Change::Passages(list)).unwrap();
            if phase == "motion" {
                lib.update(1, Change::Ribbon(Some(20 + 63 * 12))).unwrap();
            }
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
            if phase == "notes" {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
                let window = unsafe {
                    SetProcessDPIAware();
                    FindWindowW(ptr::null(), w!("HoverLibrary Rust Trial"))
                };
                let mut client = RECT::default();
                assert!(!window.is_null() && unsafe { GetClientRect(window, &mut client) } != 0);
                let scale = client.right as f32 / 1180.;
                let data = || {
                    Connection::open(library.join("library.db"))
                        .unwrap()
                        .query_row(
                            "SELECT anchor||' '||progress||' '||opened,(SELECT count(*) FROM passages),(SELECT sum(json_array_length(thoughts)) FROM passages) FROM books WHERE id=1",
                            [],
                            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
                        )
                        .unwrap()
                };
                let place = data().0;
                for (name, drag, keys) in [
                    ("library", None, &[][..]),
                    ("reflect", Some([1000., 200., 1004., 200.]), &b"NOW"[..]),
                    ("notebook", Some([800., 61., 804., 61.]), &[]),
                    ("visit", Some([500., 215., 504., 215.]), &[]),
                    ("bar", Some([300., 274., 640., 326.]), &[]),
                    ("kept", None, b"H"),
                    ("stopped", Some([500., 483., 500., 483.]), b"S"),
                    ("card", Some([300., 380., 700., 380.]), b"NHI"),
                    ("back", None, &[27, 27, 27]),
                ] {
                    if name == "notebook" {
                        for (message, state) in [(WM_KEYDOWN, 1), (WM_KEYUP, 0xC0000001)] {
                            unsafe { PostMessageW(window, message, 27, state | 1 << 16) };
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    if let Some([x0, y0, x1, y1]) = drag {
                        let at =
                            |x: f32, y: f32| (x * scale) as isize | ((y * scale) as isize) << 16;
                        for (x, held, message, state) in [
                            (x0 - 4., 0, WM_LBUTTONDOWN, 1),
                            (x0 - 3., 1, WM_LBUTTONUP, 0),
                        ] {
                            if name == "bar" {
                                unsafe {
                                    PostMessageW(window, WM_MOUSEMOVE, held, at(x, y0));
                                    PostMessageW(window, message, state, at(x, y0));
                                }
                                std::thread::sleep(Duration::from_millis(60));
                            }
                        }
                        let (press, release, mouse) = if name == "stopped" {
                            (WM_RBUTTONDOWN, WM_RBUTTONUP, 2)
                        } else {
                            (WM_LBUTTONDOWN, WM_LBUTTONUP, 1)
                        };
                        for steps in [
                            &[(WM_MOUSEMOVE, 0, x0, y0), (press, mouse, x0, y0)][..],
                            &[(WM_MOUSEMOVE, mouse, (x0 + x1) / 2., y0)],
                            &[(WM_MOUSEMOVE, mouse, x1, y1), (release, 0, x1, y1)],
                        ] {
                            for (message, held, x, y) in steps {
                                unsafe { PostMessageW(window, *message, *held, at(*x, *y)) };
                            }
                            std::thread::sleep(Duration::from_millis(60));
                        }
                        std::thread::sleep(Duration::from_millis(900));
                    }
                    for key in keys {
                        for (message, state) in [(WM_KEYDOWN, 1), (WM_KEYUP, 0xC0000001)] {
                            unsafe {
                                let code = MapVirtualKeyW((*key).into(), MAPVK_VK_TO_VSC) as isize;
                                PostMessageW(window, message, (*key).into(), state | code << 16);
                            }
                            std::thread::sleep(Duration::from_millis(60));
                        }
                        std::thread::sleep(Duration::from_millis(240));
                    }
                    if !keys.is_empty() {
                        std::thread::sleep(Duration::from_millis(1200));
                    }
                    fs::write(home.join("capture"), "").unwrap();
                    wait("done");
                    fs::remove_file(home.join("done")).unwrap();
                    let bytes = fs::read(home.join("screen.png")).unwrap();
                    fs::write(screens.join(format!("notes-{name}.png")), &bytes).unwrap();
                    assert!(captures.insert(bytes) || name == "back", "{name} is stale");
                    let (now, count, thoughts) = data();
                    assert_eq!(now, place, "{name}");
                    let expected = match name {
                        "library" => (1, 1),
                        "reflect" | "notebook" | "visit" | "bar" => (1, 2),
                        "kept" | "stopped" => (2, 2),
                        _ => (3, 3),
                    };
                    assert_eq!((count, thoughts), expected, "{name}");
                }
                let words: String = Connection::open(library.join("library.db"))
                    .unwrap()
                    .query_row(
                        "SELECT words FROM passages ORDER BY start LIMIT 1 OFFSET 1",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(
                    words,
                    "garden was full of flowers and trees in the morning.\nThe quiet garden was full of flowers and trees"
                );
                println!("Passages after the keys: {:?}", data());
                let spots: Vec<i64> = Connection::open(library.join("library.db"))
                    .unwrap()
                    .prepare("SELECT place FROM ribbons")
                    .unwrap()
                    .query_map([], |r| r.get(0))
                    .unwrap()
                    .map(Result::unwrap)
                    .collect();
                assert!(spots.len() == 1 && spots[0] > 200, "{spots:?}");
                println!("Stopped line after a right click: {spots:?}");
            }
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
                #[cfg(windows)]
                for (command, zoomed, saved) in [
                    (SC_MINIMIZE, true, "zoomed 1180 800"),
                    (SC_RESTORE, false, "normal 1180 800"),
                ] {
                    let title = w!("HoverLibrary Rust Trial");
                    let window = unsafe { FindWindowW(ptr::null(), title) };
                    assert!(
                        !window.is_null() && unsafe { IsZoomed(window) } != 0,
                        "{saved}"
                    );
                    unsafe { PostMessageW(window, WM_SYSCOMMAND, command as usize, 0) };
                    std::thread::sleep(Duration::from_millis(600));
                    assert_eq!(unsafe { IsIconic(window) } != 0, zoomed);
                    if zoomed {
                        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
                        assert!(app.wait().unwrap().success());
                        app = Command::new(&exe).arg(home).spawn().unwrap();
                        std::thread::sleep(Duration::from_millis(1200));
                    }
                    let text = fs::read_to_string(home.join("window.txt")).unwrap();
                    assert_eq!(text, saved);
                    println!("Window after the first launch: {text}");
                }
            }
            #[cfg(windows)]
            if phase == "shelf" {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F11;
                unsafe {
                    SetProcessDPIAware();
                    let title = w!("HoverLibrary Rust Trial");
                    let window = FindWindowW(ptr::null(), title);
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
                    let mut monitor = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    GetMonitorInfoW(
                        MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST),
                        &mut monitor,
                    );
                    let [own, work, whole] = [area, monitor.rcWork, monitor.rcMonitor]
                        .map(|r| (r.right - r.left, r.bottom - r.top));
                    for (step, message, value, size) in [
                        ("Maximized", WM_SYSCOMMAND, SC_MAXIMIZE as usize, work),
                        ("Full screen", WM_KEYDOWN, VK_F11 as usize, whole),
                        ("Restarted", WM_CLOSE, 0, whole),
                        ("Left", WM_KEYDOWN, VK_F11 as usize, work),
                        ("Restored", WM_SYSCOMMAND, SC_RESTORE as usize, own),
                    ] {
                        let window = FindWindowW(ptr::null(), title);
                        if message == WM_KEYDOWN {
                            PostMessageW(window, message, value, 0x570001);
                            PostMessageW(window, WM_KEYUP, value, 0xC0570001);
                        } else {
                            PostMessageW(window, message, value, 0);
                        }
                        if message == WM_CLOSE {
                            assert!(app.wait().unwrap().success());
                            app = Command::new(&exe).arg(home).spawn().unwrap();
                            std::thread::sleep(Duration::from_millis(600));
                        }
                        std::thread::sleep(Duration::from_millis(600));
                        let window = FindWindowW(ptr::null(), title);
                        let mut client = RECT::default();
                        assert!(!window.is_null() && GetClientRect(window, &mut client) != 0);
                        let shown = (client.right, client.bottom);
                        println!("{step}: {shown:?}");
                        assert_eq!(shown, size, "{step}");
                        assert_eq!(IsZoomed(window) != 0, step != "Restored", "{step}");
                    }
                    let text = fs::read_to_string(home.join("window.txt")).unwrap();
                    assert!(text.starts_with("normal "), "{text}");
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
        #[cfg(windows)]
        {
            let times = std::mem::take(&mut *SHOWN.lock().unwrap());
            println!("{phase} opened its window at {times:?} ms");
            let launches = if matches!(phase, "setup" | "shelf") {
                2
            } else {
                1
            };
            assert_eq!(times.len(), launches, "{phase} opened its window again");
        }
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
    while app.error.is_empty() && began.elapsed() < Duration::from_secs(30) {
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
        for (_, shown) in app.shown.values_mut() {
            *shown = if click < 2 {
                Instant::now() + Duration::from_secs(60)
            } else {
                Instant::now() - Duration::from_millis(501)
            };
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
        ("C:/Windows/Fonts/seguisym.ttf", "Rain 🙂", "🙂"),
        ("C:/Windows/Fonts/seguiemj.ttf", "Rain 🥲", "🥲"),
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
        for place in ["title", "kept", "typed", "visited"] {
            let home = tempdir().unwrap();
            let root = tempdir().unwrap();
            let path = home.path().join("test.fb2");
            let [name, text, words] =
                ["title", "visited", "kept"].map(|p| if p == place { title } else { "Garden" });
            let story = STORY.replace("Quiet Garden", name).replace("First", text);
            fs::write(&path, story).unwrap();
            let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
            let id = lib.import(&path).unwrap();
            let passage = Passage {
                start: 12,
                stop: 14,
                words: words.into(),
                thoughts: vec![],
                kept: 20000,
                seen: 0,
                resting: false,
            };
            lib.update(id, Change::Passages(vec![passage])).unwrap();
            let mut app = App::new(
                home.path().into(),
                Some(lib),
                Appearance::default(),
                Dialog::None,
                String::new(),
            );
            app.launch = Entrance::DURATION;
            app.notebook = Some(Notebook::new());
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
            let family = fonts.families[&FontFamily::Name("Regular".into())].clone();
            for name in ["Bold", "Italic", "BoldItalic"] {
                fonts
                    .families
                    .insert(FontFamily::Name(name.into()), family.clone());
            }
            let family = fonts.families[&FontFamily::Name("Inter".into())].clone();
            fonts.families.insert(FontFamily::Proportional, family);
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
            for _ in 0..2 {
                run(&mut app, vec![]);
            }
            if place == "typed" {
                app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
                for events in [vec![], vec![], vec![Event::Text(title.into())]] {
                    run(&mut app, events);
                }
            }
            if place == "visited" {
                let at = run(&mut app, vec![])
                    .iter()
                    .rev()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == "Garden" => {
                            Some(t.pos + t.galley.size() / 2.)
                        }
                        _ => None,
                    })
                    .unwrap();
                run(&mut app, vec![Event::PointerMoved(at)]);
                for pressed in [true, false] {
                    let press = Event::PointerButton {
                        pos: at,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    };
                    run(&mut app, vec![press]);
                }
                assert!(app.reader.is_some());
            }
            run(&mut app, vec![]);
            for name in ["Strong", "SemiBold", "Medium", "Regular"] {
                let id = FontId::new(13., FontFamily::Name(name.into()));
                assert!(
                    ctx.fonts(|f| f.has_glyphs(&id, sample)),
                    "{name} {title} {place}"
                );
            }
            assert!(ctx.fonts(|f| f.has_glyphs(&FontId::proportional(13.), sample)));
        }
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
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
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
fn release_notes_cover_this_version() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
    let latest = text.split("\n## ").nth(1).unwrap();
    let (version, changes) = latest.split_once('\n').unwrap();
    assert_eq!(version.trim(), concat!("v", env!("CARGO_PKG_VERSION")));
    assert!(changes.lines().any(|l| l.starts_with("- ")));
    assert!(!text.contains(['\u{2012}', '\u{2013}', '\u{2014}', '\u{2015}']));
    let workflow = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    assert!(workflow.contains("../CHANGELOG.md"));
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
            let changes = if built == 4 {
                "# Changes\n\n## v9.9.10\n\n- Newer\n\n## v9.9.9\n\n- **First:** `H`\n- Second\n\n## v9.9.8\n\n- Older\n"
            } else {
                "# Changes\n\n## v9.9.8\n\n- Older\n"
            };
            fs::write(dir.path().join("CHANGELOG.md"), changes).unwrap();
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
                let changed = "\n\n**What changed**\n\n- **First:** `H`\n- Second\n";
                assert_eq!(notes.ends_with(changed), built == 4, "{notes}");
                assert_eq!(notes.contains("What changed"), built == 4, "{notes}");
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

#[test]
fn passages_stay_with_their_book() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let other = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    for title in ["Other", "Quiet Garden"] {
        fs::write(&path, STORY.replace("Quiet Garden", title)).unwrap();
        lib.import(&path).unwrap();
    }
    let id = lib.books[0].id;
    let mut kept = vec![
        Passage {
            start: 3,
            stop: 9,
            words: "First\nи “last” 本".into(),
            thoughts: vec![(20000, "One\n\"two\"".into()), (20040, "Три".into())],
            kept: 20000,
            seen: 20030,
            resting: true,
        },
        Passage {
            start: 12,
            stop: 15,
            words: "last".into(),
            thoughts: vec![],
            kept: 20001,
            seen: 0,
            resting: false,
        },
    ];
    let version = lib.version;
    lib.update(id, Change::Passages(kept.clone())).unwrap();
    assert!(lib.version > version);
    assert_eq!(lib.books[0].passages, kept);
    assert!(lib.books[1].passages.is_empty());
    let version = lib.version;
    lib.update(id, Change::Position(12, -4.5, 0.35)).unwrap();
    assert_eq!(lib.version, version);
    lib.update(id, Change::Open).unwrap();
    lib.update(id, Change::Rename("Quiet Yard")).unwrap();
    assert_eq!(lib.books[0].passages, kept);
    kept[1].thoughts.push((20050, "Later".into()));
    kept.remove(0);
    kept.push(Passage {
        start: 1,
        stop: 4,
        ..kept[0].clone()
    });
    lib.update(id, Change::Passages(kept.clone())).unwrap();
    kept.swap(0, 1);
    drop(lib);
    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(lib.books[0].passages, kept);
    let copy = Library::open(home.path(), other.path(), Some(&lib), false).unwrap();
    assert_eq!(copy.books[0].passages, kept);
    assert!(copy.books[1].passages.is_empty());
    drop(copy);
    fs::remove_file(other.path().join("library.db")).unwrap();
    let copy = Library::open(home.path(), other.path(), None, true).unwrap();
    assert_eq!(copy.books[0].passages, kept);
    copy.db.execute_batch("DROP TABLE passages").unwrap();
    drop(copy);
    let copy = Library::open(home.path(), other.path(), None, true).unwrap();
    assert_eq!(copy.books[0].passages, kept);
    let meta = copy.books[0].dir.join("metadata.db");
    drop(copy);
    fs::remove_file(&meta).unwrap();
    let mut copy = Library::open(home.path(), other.path(), None, true).unwrap();
    assert_eq!(copy.books[0].passages, kept);
    assert_eq!(
        Connection::open(&meta)
            .unwrap()
            .query_row("SELECT group_concat(words) FROM passages", [], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "last,last"
    );
    copy.remove(copy.books[0].id).unwrap();
    let left: i64 = copy
        .db
        .query_row("SELECT count(*) FROM passages", [], |r| r.get(0))
        .unwrap();
    assert_eq!((left, copy.books.len()), (0, 1));
    assert_eq!(lib.books[0].passages, kept);
}

#[test]
fn libraries_without_passages_stay_unchanged() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(id, Change::Open).unwrap();
    lib.update(id, Change::Position(12, -4.5, 0.35)).unwrap();
    let files = [
        root.path().join("library.db"),
        lib.books[0].dir.join("metadata.db"),
    ];
    let tables = |file: &PathBuf| {
        Connection::open(file)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name='passages'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    };
    drop(lib);
    let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert!(lib.books[0].passages.is_empty());
    assert_eq!(files.each_ref().map(tables), [0, 0]);
    lib.update(id, Change::Passages(vec![])).unwrap();
    assert_eq!(files.each_ref().map(tables), [1, 1]);
}

#[test]
fn passages_save_in_both_files_or_in_neither() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let first = vec![Passage {
        start: 3,
        stop: 9,
        words: "First".into(),
        thoughts: vec![(20000, "Mine".into())],
        kept: 20000,
        seen: 0,
        resting: false,
    }];
    lib.update(id, Change::Passages(first.clone())).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    let words = |db: &Connection| {
        db.query_row("SELECT group_concat(words) FROM passages", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap()
    };
    let twice = [first.clone(), first.clone()].concat();
    let version = lib.version;
    assert!(lib.update(id, Change::Passages(twice)).is_err());
    Connection::open(&meta)
        .unwrap()
        .execute_batch("UPDATE books SET digest='other'")
        .unwrap();
    let mut second = first.clone();
    second[0].words = "Second".into();
    assert!(lib.update(id, Change::Passages(second.clone())).is_err());
    assert_eq!(lib.books[0].passages, first);
    assert_eq!(lib.version, version);
    assert_eq!(words(&lib.db), "First");
    assert_eq!(words(&Connection::open(&meta).unwrap()), "First");
    let digest = lib.books[0].digest.clone();
    Connection::open(&meta)
        .unwrap()
        .execute("UPDATE books SET digest=?", [digest])
        .unwrap();
    lib.update(id, Change::Passages(second)).unwrap();
    assert_eq!(words(&lib.db), "Second");
    assert_eq!(words(&Connection::open(&meta).unwrap()), "Second");
    drop(lib);
    for file in [root.path().join("library.db"), meta] {
        Connection::open(file)
            .unwrap()
            .execute("UPDATE passages SET thoughts='plain words'", [])
            .unwrap();
    }
    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(
        lib.books[0].passages[0].thoughts,
        [(20000, "plain words".to_owned())]
    );
}

#[test]
fn damaged_files_never_lose_passages() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let mut expected = HashMap::new();
    for n in 0..2 {
        fs::write(&path, STORY.replace("Quiet Garden", &format!("Book {n}"))).unwrap();
        let id = lib.import(&path).unwrap();
        let kept: Vec<_> = (0..60)
            .map(|i| Passage {
                start: i * 10,
                stop: i * 10 + 5,
                words: format!("{n} {i} words by the river ").repeat(if i == 7 { 180 } else { 6 }),
                thoughts: vec![(20000, format!("{n} {i} thought ").repeat(4))],
                kept: 20000,
                seen: 0,
                resting: i % 2 == 0,
            })
            .collect();
        lib.update(id, Change::Passages(kept.clone())).unwrap();
        expected.insert(
            lib.books
                .iter()
                .find(|b| b.id == id)
                .unwrap()
                .digest
                .clone(),
            kept,
        );
    }
    let meta = lib.books[0].dir.join("metadata.db");
    let words: Vec<_> = expected[&lib.books[0].digest]
        .iter()
        .map(|p| p.words.clone())
        .collect();
    drop(lib);
    for file in [root.path().join("library.db"), meta.clone()] {
        let good = fs::read(&file).unwrap();
        let mut rebuilt = 0;
        for page in 0..good.len() / 4096 {
            let mut bad = good.clone();
            bad[page * 4096..(page + 1) * 4096].fill(0xa5);
            fs::write(&file, &bad).unwrap();
            let lib = Library::open(home.path(), root.path(), None, true).unwrap();
            for book in &lib.books {
                assert!(book.passages == expected[&book.digest], "{page} {file:?}");
            }
            if let Some(damaged) = &lib.recovered {
                rebuilt += 1;
                fs::remove_file(damaged).unwrap();
            }
            drop(lib);
            let saved: rusqlite::Result<Vec<String>> = Connection::open(&meta)
                .unwrap()
                .prepare("SELECT words FROM passages ORDER BY start")
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect();
            assert!(saved.is_ok_and(|saved| saved == words), "{page} {file:?}");
            rebuilt += usize::from(file == meta && fs::read(&file).unwrap() != bad);
            fs::write(&file, &good).unwrap();
        }
        assert!(rebuilt > 4, "{rebuilt} {file:?}");
    }
}

#[test]
fn one_passage_returns_each_day() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let mut ids = vec![];
    for title in ["Other", "Quiet Garden"] {
        fs::write(&path, STORY.replace("Quiet Garden", title)).unwrap();
        ids.push(lib.import(&path).unwrap());
    }
    lib.update(ids[1], Change::Open).unwrap();
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
    let local: String = lib
        .db
        .query_row(
            "SELECT date(?*86400,'unixepoch')=date('now','localtime')",
            [today],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
        .to_string();
    assert_eq!(local, "1");
    for hour in 0..24 {
        let at = 1_790_000_000 + hour * 3600;
        let day = TODAY.replace("'now'", &format!("{at},'unixepoch'"));
        let same: bool = lib
            .db
            .query_row(
                &format!(
                    "SELECT date(({day})*86400,'unixepoch')=date({at},'unixepoch','localtime')"
                ),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(same, "{hour}");
    }
    let passage = |start: usize, kept: i64| Passage {
        start,
        stop: start + 5,
        words: format!("Passage {start}"),
        thoughts: vec![],
        kept,
        seen: 0,
        resting: false,
    };
    lib.update(
        ids[1],
        Change::Passages(vec![passage(0, today), passage(10, today - 1)]),
    )
    .unwrap();
    let mut other = passage(20, today - 9);
    other.thoughts = vec![(today - 2, "Later thought".into())];
    lib.update(ids[0], Change::Passages(vec![other])).unwrap();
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
    for name in [
        "Display", "Strong", "SemiBold", "Medium", "Regular", "Icons",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let mut show = |app: &mut App, day: i64, width: f32| -> Vec<String> {
        app.day = (today + day, Some(Instant::now()));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with("Passage") => {
                    Some(t.galley.text().to_owned())
                }
                _ => None,
            })
            .collect()
    };
    let saved = |start: usize| -> (i64, i64) {
        let index = Connection::open(root.path().join("library.db")).unwrap();
        let seen = index
            .query_row("SELECT seen FROM passages WHERE start=?", [start], |r| {
                r.get(0)
            })
            .unwrap();
        let digest: String = index
            .query_row(
                "SELECT digest FROM books JOIN passages ON book=id WHERE start=?",
                [start],
                |r| r.get(0),
            )
            .unwrap();
        let dir = fs::read_dir(root.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().ends_with(&digest[..12]))
            .unwrap();
        let volume = Connection::open(dir.join("metadata.db"))
            .unwrap()
            .query_row("SELECT seen FROM passages WHERE start=?", [start], |r| {
                r.get(0)
            })
            .unwrap();
        (seen, volume)
    };
    app.launch = Entrance::DURATION;
    for day in 0..5 {
        assert!(show(&mut app, day, 1180.).is_empty(), "{day}");
        assert_eq!(app.marked, None);
    }
    app.launch = 0.2;
    show(&mut app, 5, 1180.);
    assert_eq!((app.marked, saved(20)), (Some(ids[0]), (0, 0)));
    app.launch = Entrance::DURATION;
    assert_eq!(show(&mut app, 5, 1180.), ["Passage 20"]);
    assert_eq!(saved(20), (today + 5, today + 5));
    for day in 0..5 {
        assert!(show(&mut app, day, 1180.).is_empty(), "{day}");
    }
    for _ in 0..3 {
        assert_eq!(show(&mut app, 5, 1180.), ["Passage 20"]);
    }
    assert!(show(&mut app, 6, 1100.).is_empty());
    assert_eq!(saved(10), (0, 0));
    assert_eq!(show(&mut app, 6, 2048.), ["Passage 10"]);
    assert_eq!(show(&mut app, 7, 1180.), ["Passage 0"]);
    for day in [8, 20, 34] {
        assert!(show(&mut app, day, 1180.).is_empty(), "{day}");
    }
    assert_eq!(show(&mut app, 35, 1180.), ["Passage 20"]);
    assert_eq!(show(&mut app, 40, 1180.), ["Passage 10"]);
    let books = &mut app.lib.as_mut().unwrap().books;
    let book = books.iter_mut().find(|b| b.id == ids[1]).unwrap();
    book.passages[1].resting = true;
    assert!(show(&mut app, 40, 1180.).is_empty());
    assert_eq!(show(&mut app, 41, 1180.), ["Passage 0"]);
    assert!(show(&mut app, 64, 1180.).is_empty());
    assert_eq!(show(&mut app, 65, 1180.), ["Passage 20"]);
    assert_eq!(show(&mut app, 71, 1180.), ["Passage 0"]);
    let books = &mut app.lib.as_mut().unwrap().books;
    let book = books.iter_mut().find(|b| b.id == ids[1]).unwrap();
    book.passages[1].resting = false;
    book.passages[1].seen = today + 90000;
    assert_eq!(show(&mut app, 72, 1180.), ["Passage 10"]);
    let books = &mut app.lib.as_mut().unwrap().books;
    for book in books.iter_mut() {
        book.passages.clear();
    }
    books[0].passages.push(passage(30, today + 101));
    assert!(show(&mut app, 100, 1180.).is_empty());
    assert!(show(&mut app, 107, 1180.).is_empty());
    assert_eq!(show(&mut app, 108, 1180.), ["Passage 30"]);
    let books = &mut app.lib.as_mut().unwrap().books;
    books[0].passages = vec![passage(40, today), passage(50, today)];
    assert_eq!(show(&mut app, 200, 1180.), ["Passage 40"]);
    app.lib.as_mut().unwrap().books[0].passages.remove(0);
    assert!(show(&mut app, 200, 1180.).is_empty());
    let mut app = App::new(
        home.path().into(),
        app.lib,
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    app.updates = Some(UpdateCheck {
        available: None,
        failed: None,
    });
    app.launch = Entrance::DURATION;
    assert!(show(&mut app, 200, 1180.).is_empty());
    assert_eq!(show(&mut app, 201, 1180.), ["Passage 50"]);
}

#[test]
fn returning_passage_sits_beside_last_read() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(id, Change::Open).unwrap();
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
    let words = "Long words from a quiet garden ".repeat(40);
    lib.update(
        id,
        Change::Passages(vec![Passage {
            start: 14,
            stop: 19,
            words,
            thoughts: vec![],
            kept: today - 7,
            seen: 0,
            resting: false,
        }]),
    )
    .unwrap();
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
    app.launch = Entrance::DURATION;
    app.lettered = true;
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display", "Strong", "SemiBold", "Medium", "Regular", "Icons",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let mut time = 0.;
    let mut run = |app: &mut App, width: f32, events: Vec<Event>| {
        time += 0.5;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes
    };
    for width in [1119., 1120., 1180., 1500., 2048., 3000.] {
        run(&mut app, width, vec![]);
        let shapes = run(&mut app, width, vec![]);
        let panels: Vec<Rect> = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Rect(r) if r.rect.height() == 200. && r.corner_radius.nw == 16 => {
                    Some(r.rect)
                }
                _ => None,
            })
            .collect();
        let labels: HashMap<_, _> = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => {
                    Some((t.galley.text(), Rect::from_min_size(t.pos, t.galley.size())))
                }
                _ => None,
            })
            .collect();
        if width < 1120. {
            assert_eq!(panels.len(), 1, "{width}");
            assert!(!labels.contains_key("From Your Notebook"));
            assert_eq!(panels[0].right(), width - 40.);
            continue;
        }
        let [reading, card] = panels[..] else {
            panic!("{width} {panels:?}")
        };
        assert_eq!(card.left() - reading.right(), 24., "{width}");
        assert_eq!(card.y_range(), reading.y_range());
        assert!(card.width() >= 340. && card.width() <= 520.);
        assert!(card.right() <= width - 40. && (width > 1700. || card.right() == width - 40.));
        assert!(reading.width() > 640. && reading.width() <= 1100.);
        assert!(reading.contains_rect(labels["Continue Reading"]));
        assert!(card.contains_rect(labels["From Your Notebook"]));
        let quote = labels
            .iter()
            .find(|(t, _)| t.starts_with("Long words"))
            .unwrap()
            .1;
        assert!(card.shrink(16.).contains_rect(*quote), "{quote:?} {card:?}");
        assert_eq!(
            shapes
                .iter()
                .filter(|s| {
                    matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Quiet Garden" && card.contains(t.pos))
                })
                .count(),
            1
        );
    }
    for (x, opens) in [(400., true), (764., false), (1000., false)] {
        app.reader = None;
        app.note = None;
        for _ in 0..3 {
            run(&mut app, 1180., vec![]);
        }
        let at = pos2(x, 200.);
        app.fade.clear();
        run(&mut app, 1180., vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run(
                &mut app,
                1180.,
                vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        assert_eq!(app.reader.is_some(), opens, "{x}");
        assert_eq!(app.note.is_some(), x == 1000., "{x}");
    }
    app.note = None;
    for width in [1120., 1180., 2048.] {
        app.naming = Some((id, "Quiet Garden".into(), Instant::now(), false));
        run(&mut app, width, vec![]);
        let shapes = run(&mut app, width, vec![]);
        let field = shapes.iter().find_map(|s| match &s.shape {
            Shape::Rect(r) if r.stroke.width == 3. => Some(r.rect),
            _ => None,
        });
        let label = shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Continue Reading" => Some(t.pos.x),
            _ => None,
        });
        assert!(field.unwrap().right() < label.unwrap(), "{width}");
    }
}

#[test]
fn notebook_button_fits_every_window() {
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
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for (key, bytes) in [
        (
            "Medium",
            include_bytes!(concat!(env!("OUT_DIR"), "/Inter-500.ttf")).as_slice(),
        ),
        (
            "SemiBold",
            include_bytes!(concat!(env!("OUT_DIR"), "/Inter-600.ttf")).as_slice(),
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
    for name in ["Strong", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    for width in (560..1300).step_by(4) {
        let width = width as f32;
        let mut tops = vec![];
        for pending in [false, true] {
            app.updates = Some(UpdateCheck {
                available: pending.then(|| Version::new(12, 10, 10)),
                failed: None,
            });
            let mut labels: HashMap<String, Rect> = HashMap::new();
            let mut plants = Rect::NOTHING;
            for _ in 0..2 {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 500.))),
                    ..Default::default()
                };
                let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
                app.garden.as_mut().unwrap().days = 5000;
                app.garden.as_mut().unwrap().elapsed = 4.;
                labels = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Text(t) => Some((
                            t.galley.text().to_owned(),
                            Rect::from_min_size(t.pos, t.galley.size()),
                        )),
                        _ => None,
                    })
                    .collect();
                plants = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Circle(c) => Some(c.visual_bounding_rect()),
                        _ => None,
                    })
                    .fold(Rect::NOTHING, Rect::union);
            }
            let row = [
                "Library",
                concat!("v", env!("CARGO_PKG_VERSION")),
                "v12.10.10 available",
                "Update and restart",
                "Check for updates",
                "Notebook",
                "Library Folder…",
                " Add Book",
            ];
            let shown: Vec<_> = row.iter().filter_map(|t| labels.get(*t)).collect();
            assert_eq!(shown.len(), if pending { 8 } else { 6 }, "{width}");
            for (i, a) in shown.iter().enumerate() {
                assert!(a.left() > 0. && a.right() < width, "{width} {a:?}");
                assert!(
                    !plants.intersects(**a) || i == 0,
                    "{width} {plants:?} {a:?}"
                );
                for b in &shown[i + 1..] {
                    let apart = a.expand2(vec2(3., -1.));
                    assert!(
                        !apart.intersects(b.expand2(vec2(3., -1.))),
                        "{width} {a:?} {b:?}"
                    );
                }
            }
            tops.push(labels["Notebook"].top());
        }
        let [check, notebook, folder, add] = ["check", "notebook", "folder", "add"]
            .map(|name| ctx.read_response(Id::new(name)).unwrap().rect);
        assert_eq!(add.left() - folder.right(), 12., "{width}");
        for (a, b) in [(check, notebook), (notebook, folder)] {
            if (a.center().y - b.center().y).abs() < 1. && a.right() < b.left() {
                assert_eq!(b.left() - a.right(), 12., "{width}");
            }
        }
        assert_eq!(tops[0], tops[1], "{width}");
    }
}

#[test]
fn coffee_button_opens_one_page_and_never_a_book() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display",
        "Strong",
        "Medium",
        "Icons",
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/Inter-600.ttf")).as_slice();
    fonts
        .font_data
        .insert("SemiBold".into(), FontData::from_static(bytes).into());
    fonts
        .families
        .insert(FontFamily::Name("SemiBold".into()), vec!["SemiBold".into()]);
    let mut native = eframe::Frame::_new_kittest();
    let cup = Id::new("coffee");
    let mut folds = vec![];
    for count in [0, 1, 4, 16] {
        let root = tempdir().unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        for n in 0..count {
            let path = home.path().join("test.fb2");
            fs::write(&path, STORY.replace("Quiet Garden", &format!("Book {n}"))).unwrap();
            let id = lib.import(&path).unwrap();
            if n + 1 == count {
                lib.update(id, Change::Open).unwrap();
                lib.update(id, Change::Position(10, 0., 0.4)).unwrap();
            }
        }
        let ids: Vec<i64> = lib.books.iter().map(|b| b.id).collect();
        let mut app = App::new(
            home.path().into(),
            Some(lib),
            Appearance::default(),
            Dialog::None,
            String::new(),
        );
        app.launch = Entrance::DURATION;
        let ctx = Context::default();
        ctx.set_fonts(fonts.clone());
        let mut time = 0.;
        for size in [vec2(1180., 800.), vec2(560., 440.), vec2(2048., 1100.)] {
            let mut frame = |app: &mut App, wait: f64, events: Vec<Event>| {
                time += wait;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    time: Some(time),
                    focused: true,
                    events,
                    ..Default::default()
                };
                let out = ctx.run(input, |ctx| app.update(ctx, &mut native));
                app.garden.as_mut().unwrap().elapsed = 4.;
                let label = out.shapes.iter().any(
                    |s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Buy me a coffee"),
                );
                let pages: Vec<_> = out
                    .platform_output
                    .commands
                    .iter()
                    .filter_map(|c| match c {
                        OutputCommand::OpenUrl(page) => Some(page.clone()),
                        _ => None,
                    })
                    .collect();
                let area = ctx.read_response(cup).unwrap().rect;
                let books: Vec<Rect> = ids
                    .iter()
                    .filter_map(|id| ctx.read_response(Id::new(("book", *id, app.epoch))))
                    .map(|r| r.rect)
                    .collect();
                let rest = out.viewport_output[&ViewportId::ROOT].repaint_delay;
                (label, pages, area, books, rest)
            };
            let button = |pos, button, pressed| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let away = pos2(size.x / 2., 20.);
            for place in [0., f32::MAX] {
                app.shelf = (place, place, place, place, false);
                frame(&mut app, 1., vec![Event::PointerMoved(away)]);
                for _ in 0..3 {
                    frame(&mut app, 1., vec![]);
                }
                let (label, pages, area, books, rest) = frame(&mut app, 1., vec![]);
                let what = format!("{count} {size:?} {place} {area:?}");
                let corner = size.to_pos2() - vec2(40., 24.);
                assert!(area.top() > 138. && pages.is_empty(), "{what}");
                assert_eq!(label, area.width() > 100., "{what}");
                assert!(label || place == 0., "{what}");
                if label {
                    let width = cafe::WIDTH.min(size.x - 232.);
                    let scene = Rect::from_min_max(corner - vec2(width, cafe::HEIGHT), corner);
                    assert_eq!(area.center().x, scene.center().x, "{what}");
                    assert!(scene.contains_rect(area), "{what}");
                    assert!(!books.iter().any(|b| b.intersects(scene)), "{what}");
                    assert!(rest < Duration::from_millis(200), "{what}");
                } else {
                    assert_eq!(area.max, corner, "{what}");
                    assert_eq!(area.size(), Vec2::splat(40.), "{what}");
                    let wait = Instant::now();
                    while frame(&mut app, 0.1, vec![]).4 < Duration::from_secs(1) {
                        assert!(wait.elapsed() < Duration::from_secs(30), "{what}");
                    }
                }
                folds.push((count, size.x, label));
            }
            app.shelf = (0., 0., 0., 0., false);
            frame(&mut app, 1., vec![]);
            let (folded, _, area, books, _) = frame(&mut app, 1., vec![]);
            let folded = !folded;
            let center = area.right_center() - vec2(20., 0.);
            frame(&mut app, 1., vec![Event::PointerMoved(center)]);
            for _ in 0..8 {
                frame(&mut app, 0.1, vec![]);
            }
            let (label, _, wide, _, _) = frame(&mut app, 0.1, vec![]);
            assert!(label && wide.width() > 120.);
            let under = books.iter().find(|b| b.intersects(wide)).copied();
            assert!(folded || under.is_none(), "{count} {size:?}");
            if count == 16 && size.x == 1180. {
                assert!(under.is_some());
            }
            let at = under.map_or(center, |b| b.intersect(wide).center());
            for _ in 0..2 {
                frame(&mut app, 0.5, vec![Event::PointerMoved(at)]);
            }
            assert!(app.lifts.is_empty(), "{count} {size:?}");
            let press = |pressed| button(at, PointerButton::Primary, pressed);
            let mut opened = vec![];
            for turn in 0..2 {
                for pressed in [true, false] {
                    opened.extend(frame(&mut app, 0.03, vec![press(pressed)]).1);
                }
                assert_eq!(opened.len(), 1, "{count} {size:?} {turn}");
                assert!(app.treated.take().is_some() || turn == 1);
                assert!(app.reader.is_none(), "{count} {size:?} {turn}");
            }
            assert!(opened[0].new_tab);
            let address = opened[0].url.strip_prefix("https://").unwrap();
            assert_eq!(address, "ko-fi.com/switch336024");
            app.treated = Some(Instant::now() + Duration::from_secs(600));
            for pressed in [true, false] {
                assert!(frame(&mut app, 0.7, vec![press(pressed)]).1.is_empty());
            }
            app.treated = None;
            for pressed in [true, false] {
                let click = button(at, PointerButton::Secondary, pressed);
                assert!(frame(&mut app, 0.7, vec![click]).1.is_empty());
            }
            assert!(!Popup::is_any_open(&ctx), "{count} {size:?}");
            let beside = under.map_or(at - vec2(0., 60.), |b| {
                pos2(b.left() + 20., (b.top() + 20.).max(wide.top() - 60.))
            });
            assert!(!wide.contains(beside), "{count} {size:?}");
            let edge = wide.left_center() + vec2(12., 0.);
            for [from, to] in [[at, beside], [beside, center], [edge, center]] {
                if from == edge {
                    if !folded {
                        continue;
                    }
                    frame(&mut app, 1., vec![Event::PointerMoved(away)]);
                    frame(&mut app, 1., vec![]);
                }
                for event in [
                    Event::PointerMoved(from),
                    button(from, PointerButton::Primary, true),
                    Event::PointerMoved(to),
                    button(to, PointerButton::Primary, false),
                ] {
                    let what = format!("{count} {size:?} {from:?} {to:?} {event:?}");
                    assert!(frame(&mut app, 0.7, vec![event]).1.is_empty());
                    assert!(app.reader.is_none(), "{what}");
                }
            }
            app.error = "Something else".into();
            frame(&mut app, 1., vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                assert!(frame(&mut app, 0.7, vec![press(pressed)]).1.is_empty());
            }
            app.error.clear();
            assert!(app.reader.is_none(), "{count} {size:?}");
            for _ in 0..12 {
                frame(&mut app, 0.1, vec![Event::PointerMoved(away)]);
            }
            if folded {
                let wait = Instant::now();
                while frame(&mut app, 0.1, vec![]).4 < Duration::from_secs(1) {
                    assert!(wait.elapsed() < Duration::from_secs(30), "{count} {size:?}");
                }
            }
        }
    }
    let shown = |count, width| {
        let mut found = folds.iter().filter(|f| f.0 == count && f.1 == width);
        found.next().unwrap().2 && found.next().unwrap().2
    };
    assert!([1180., 560., 2048.].into_iter().all(|w| shown(0, w)));
    assert!(shown(1, 1180.) && shown(1, 2048.) && !shown(1, 560.));
    assert!(shown(4, 1180.) && shown(4, 2048.) && !shown(4, 560.));
    assert!(!shown(16, 1180.) && !shown(16, 560.));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let readme = fs::read_to_string(root.join("README.md")).unwrap();
    let button = "[![Buy me a coffee](docs/coffee.svg)](https://ko-fi.com/switch336024)";
    assert!(readme.find(button).unwrap() < readme.find("## Screenshots").unwrap());
    let picture = fs::read_to_string(root.join("docs/coffee.svg")).unwrap();
    assert!(picture.starts_with("<svg") && picture.contains("<title>Buy me a coffee</title>"));
}

#[test]
fn coffee_conversations_and_outfits_rotate_across_launches() {
    use conversations::CONVERSATIONS;
    use std::collections::HashSet;
    assert!(CONVERSATIONS.len() >= 120);
    assert_eq!(
        CONVERSATIONS.iter().collect::<HashSet<_>>().len(),
        CONVERSATIONS.len()
    );
    for text in CONVERSATIONS.iter().flatten() {
        assert!((1..=45).contains(&text.chars().count()), "{text}");
    }
    let home = tempdir().unwrap();
    fs::write(home.path().join("cafe.txt"), "damaged").unwrap();
    let mut clothes = [HashSet::new(), HashSet::new()];
    let mut last = [Vec::new(), Vec::new()];
    let mut stories = HashSet::new();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Medium", "SemiBold", "Strong"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    for visit in 0..=CONVERSATIONS.len() {
        let mut state = cafe::Cafe::new(home.path());
        state.draw = if visit < 5 { 0 } else { visit - 1 };
        if visit == CONVERSATIONS.len() {
            assert_eq!(state.story, 0);
            break;
        }
        assert!(stories.insert(state.story));
        let output = ctx.run(
            RawInput {
                time: Some(visit as f64),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    cafe::Coffee {
                        state: &mut state,
                        corner: pos2(520., 416.),
                        folded: false,
                        kazakh_day: false,
                        animate: false,
                        live: true,
                    }
                    .ui(ui);
                });
            },
        );
        let image = output
            .textures_delta
            .set
            .iter()
            .find_map(|(_, delta)| {
                let ImageData::Color(image) = &delta.image;
                (image.size == [180, 68]).then_some(image)
            })
            .unwrap();
        for side in 0..2 {
            let mut shirt = Vec::new();
            for y in 31..45 {
                for x in 12..29 {
                    shirt.push(image[(if side == 0 { x } else { 179 - x }, y)]);
                }
            }
            assert_ne!(last[side], shirt, "{side} {visit}");
            clothes[side].insert(shirt.clone());
            last[side] = shirt;
        }
    }
    assert_eq!(clothes.map(|set| set.len()), [6, 6]);
}

#[test]
fn kazakh_outfits_follow_the_local_calendar_even_across_midnight() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Medium", "SemiBold", "Strong", "Display", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut native = eframe::Frame::_new_kittest();
    let mut time = 0.;
    let mut reference = None;
    for year in [2026, 2028] {
        let lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let mut app = App::new(
            home.path().into(),
            Some(lib),
            Appearance::default(),
            Dialog::None,
            String::new(),
        );
        app.launch = Entrance::DURATION;
        for (date, fixed) in [
            ("03-20", false),
            ("03-21", true),
            ("03-22", true),
            ("03-23", true),
            ("03-24", false),
            ("10-24", false),
            ("10-25", true),
            ("10-26", false),
            ("12-15", false),
            ("12-16", true),
            ("12-17", true),
            ("12-18", false),
        ] {
            let day = app
                .lib
                .as_ref()
                .unwrap()
                .db
                .query_row(
                    "SELECT unixepoch(?1)/86400",
                    [format!("{year}-{date}")],
                    |row| row.get(0),
                )
                .unwrap();
            app.day = (day, Some(Instant::now()));
            for restart in [false, true] {
                if restart || app.cafe.is_none() {
                    let mut state = cafe::Cafe::new(home.path());
                    state.draw = 0;
                    state.story = 0;
                    app.cafe = Some(state);
                }
                time += 1.;
                let out = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                        time: Some(time),
                        focused: false,
                        ..Default::default()
                    },
                    |ctx| app.update(ctx, &mut native),
                );
                let outfits = app.cafe.as_ref().unwrap().outfits.unwrap();
                assert_eq!(outfits == [5, 5], fixed, "{year}-{date} {restart}");
                if fixed && restart {
                    let image = out
                        .textures_delta
                        .set
                        .iter()
                        .find_map(|(_, delta)| {
                            let ImageData::Color(image) = &delta.image;
                            (image.size == [180, 68]).then_some(image)
                        })
                        .unwrap();
                    assert_eq!(reference.get_or_insert_with(|| image.clone()), image);
                    let gold = Color32::from_rgb(255, 221, 120);
                    assert!((14..33).any(|x| image[(x, 7)] == gold));
                    assert!((0..14).all(|y| (145..170).all(|x| image[(x, y)] != gold)));
                    for mut columns in [14..33, 147..166] {
                        assert!(columns.any(|x| image[(x, 38)] == gold));
                    }
                }
            }
        }
        app.midnight = Some(UNIX_EPOCH);
        time += 1.;
        let _ = ctx.run(
            RawInput {
                time: Some(time),
                ..Default::default()
            },
            |ctx| app.update(ctx, &mut native),
        );
        let local: i64 = app
            .lib
            .as_ref()
            .unwrap()
            .db
            .query_row(TODAY, [], |r| r.get(0))
            .unwrap();
        assert_eq!(app.day.0, local);
        assert!(app.midnight.unwrap() > SystemTime::now());
    }
}

#[test]
fn a_skipped_midnight_never_keeps_the_library_busy() {
    use eframe::App as _;
    use rusqlite::ffi;
    unsafe extern "C" fn past(
        call: *mut ffi::sqlite3_context,
        _: std::ffi::c_int,
        _: *mut *mut ffi::sqlite3_value,
    ) {
        unsafe { ffi::sqlite3_result_int64(call, 1_750_000_000) };
    }
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let code = unsafe {
        ffi::sqlite3_create_function_v2(
            lib.db.handle(),
            c"unixepoch".as_ptr(),
            -1,
            ffi::SQLITE_UTF8,
            std::ptr::null_mut(),
            Some(past),
            None,
            None,
            None,
        )
    };
    assert_eq!(code, ffi::SQLITE_OK);
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    app.launch = Entrance::DURATION;
    app.garden = Some(Garden {
        days: 1,
        growing: false,
        elapsed: 4.,
    });
    app.updates = Some(UpdateCheck {
        available: None,
        failed: None,
    });
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Medium", "SemiBold", "Strong", "Display", "Icons"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut native = eframe::Frame::_new_kittest();
    let mut rest = Duration::ZERO;
    for step in 0..60 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            time: Some(f64::from(step)),
            focused: false,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut native));
        rest = out.viewport_output[&ViewportId::ROOT].repaint_delay;
    }
    assert!(app.midnight.unwrap() < SystemTime::now());
    assert!(rest > Duration::from_millis(500), "{rest:?}");
    assert!(rest <= Duration::from_secs(1), "{rest:?}");
}

#[test]
fn coffee_friends_take_turns_talking_drinking_and_cheering() {
    use conversations::CONVERSATIONS;
    let home = tempdir().unwrap();
    let ctx = Context::default();
    let mut state = cafe::Cafe::new(home.path());
    state.draw = 0;
    let mut fonts = FontDefinitions::default();
    for name in ["Medium", "SemiBold", "Strong"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let id = Id::new("coffee");
    let mut time = 0.;
    let mut image = Arc::new(ColorImage::filled([180, 68], Color32::TRANSPARENT));
    let mut frame = |state: &mut cafe::Cafe, seconds: f64, animate: bool, events: Vec<Event>| {
        time += seconds;
        let out = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(560., 440.))),
                time: Some(time),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    cafe::Coffee {
                        state,
                        corner: pos2(520., 416.),
                        folded: false,
                        kazakh_day: false,
                        animate,
                        live: true,
                    }
                    .ui(ui);
                });
            },
        );
        for (_, delta) in out.textures_delta.set {
            let ImageData::Color(pixels) = delta.image;
            if pixels.size == [180, 68] {
                assert_eq!(delta.options, TextureOptions::NEAREST);
                image = pixels;
            }
        }
        let cups = [32..51, 129..148].map(|columns| {
            (0..68)
                .find(|&y| {
                    columns
                        .clone()
                        .any(|x| image[(x, y)] == Color32::from_rgb(223, 84, 65))
                })
                .unwrap()
        });
        let text = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() != "Buy me a coffee" => Some(t.galley.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        (
            text,
            cups,
            image.clone(),
            out.viewport_output[&ViewportId::ROOT].repaint_delay,
        )
    };
    let (first, resting, before, _) = frame(&mut state, 0., true, vec![]);
    assert_eq!(first[0].text(), CONVERSATIONS[0][0]);
    assert_eq!(resting[0], resting[1]);
    let heads = [0..50, 130..180].map(|columns| {
        let mut bounds = Rect::NOTHING;
        for y in 0..23 {
            for x in columns.clone() {
                if before[(x, y)].a() > 0 {
                    bounds.extend_with(pos2(x as f32, y as f32));
                }
            }
        }
        bounds
    });
    assert!(
        (heads[0].width() - heads[1].width()).abs() <= 1.,
        "{heads:?}"
    );
    assert!((heads[0].top() - heads[1].top()).abs() <= 1., "{heads:?}");
    let hair = Color32::from_rgb(48, 40, 54);
    assert!((140..174).any(|x| before[(x, 10)] == hair && before[(x, 32)] == hair));
    assert!((145..160).any(|x| before[(x, 25)] == Color32::from_rgb(173, 67, 67)));
    let (typing, _, talking, _) = frame(&mut state, 0.75, true, vec![]);
    assert_eq!(first[0].size(), typing[0].size());
    let revealed = typing[0]
        .job
        .sections
        .iter()
        .filter(|s| s.format.color.a() != 0)
        .count();
    assert!((5..=9).contains(&revealed), "{revealed}");
    assert_ne!(before, talking);
    let bubble = ctx.read_response(id.with(0usize)).unwrap().rect;
    for pressed in [true, false] {
        frame(
            &mut state,
            0.03,
            true,
            vec![
                Event::PointerMoved(bubble.center()),
                Event::PointerButton {
                    pos: bubble.center(),
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    assert!(state.paused);
    let paused = state.elapsed;
    for _ in 0..4 {
        frame(&mut state, 10., true, vec![Event::PointerGone]);
    }
    assert_eq!(state.elapsed, paused);
    let resume = bubble.right_bottom() - vec2(12., -4.);
    for pressed in [true, false] {
        frame(
            &mut state,
            0.03,
            true,
            vec![
                Event::PointerMoved(resume),
                Event::PointerButton {
                    pos: resume,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    assert!(!state.paused);
    for turn in 0..4 {
        let typing = CONVERSATIONS[0][turn].chars().count() as f32 * 0.11;
        state.elapsed = typing + 1.7;
        let (text, cups, _, _) = frame(&mut state, 0.01, true, vec![Event::PointerGone]);
        assert_eq!(state.turn, turn);
        assert_eq!(text[turn % 2].text(), CONVERSATIONS[0][turn]);
        if turn > 0 {
            assert_eq!(text[1 - turn % 2].text(), CONVERSATIONS[0][turn - 1]);
        }
        assert_eq!(cups[turn % 2], resting[turn % 2]);
        assert!(cups[1 - turn % 2] < resting[1 - turn % 2]);
        state.elapsed = typing + 5.8;
        frame(&mut state, 0.01, true, vec![]);
        assert_eq!(state.turn, turn);
        for _ in 0..12 {
            frame(&mut state, 0.5, true, vec![]);
            if state.turn != turn {
                break;
            }
        }
        assert_eq!(state.turn, (turn + 1) % 4);
    }
    assert_eq!(state.story, 1);
    assert_eq!(cafe::Cafe::new(home.path()).story, 2);
    let button = ctx.read_response(id).unwrap().rect.center();
    for _ in 0..20 {
        frame(&mut state, 0.05, true, vec![Event::PointerMoved(button)]);
    }
    let held = state.elapsed;
    let (cheers, cups, _, _) = frame(&mut state, 0.2, true, vec![]);
    assert_eq!(held, state.elapsed);
    assert_eq!(cheers.iter().filter(|g| g.text() == "YAAAAAY!!").count(), 2);
    assert!(cups.iter().all(|y| *y < 15));
    let (whole, still, _, _) = frame(&mut state, 0.1, false, vec![Event::PointerGone]);
    assert_eq!(still, resting);
    assert!(
        whole
            .iter()
            .all(|g| g.job.sections.iter().all(|s| s.format.color.a() == 255))
    );
    let wait = Instant::now();
    let delay = loop {
        let (_, _, _, delay) = frame(&mut state, 0.01, false, vec![]);
        if delay > Duration::from_secs(5) {
            break delay;
        }
        assert!(wait.elapsed() < Duration::from_secs(30));
    };
    assert!(delay < Duration::from_secs(15));
    frame(&mut state, delay.as_secs_f64() + 0.05, false, vec![]);
    assert_eq!(state.turn, 1);
}

#[test]
fn folded_coffee_card_fades_out_after_the_pointer_leaves() {
    let home = tempdir().unwrap();
    let ctx = Context::default();
    let mut state = cafe::Cafe::new(home.path());
    let mut fonts = FontDefinitions::default();
    for name in ["Medium", "SemiBold", "Strong"] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut time = 0.;
    let mut frame = |folded: bool, animate: bool, pointer: Option<Pos2>| {
        time += 1. / 60.;
        let out = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                time: Some(time),
                focused: true,
                events: pointer.map(Event::PointerMoved).into_iter().collect(),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    cafe::Coffee {
                        state: &mut state,
                        corner: pos2(1140., 776.),
                        folded,
                        kazakh_day: false,
                        animate,
                        live: true,
                    }
                    .ui(ui);
                });
            },
        );
        let ink = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Rect(r) if r.rect.width() == 260. && r.blur_width == 0. => Some(r.fill.a()),
            _ => None,
        });
        (ink, out.viewport_output[&ViewportId::ROOT].repaint_delay)
    };
    let id = Id::new("coffee");
    let [cup, away] = [pos2(1120., 756.), pos2(300., 300.)];
    for animate in [true, false] {
        assert_eq!(frame(true, animate, Some(away)).0, None);
        for (place, end) in [(cup, 255), (away, 0)] {
            let inks: Vec<u8> = (0..30)
                .map(|n| frame(true, animate, (n == 0).then_some(place)))
                .map(|(ink, _)| ink.unwrap_or(0))
                .collect();
            let steps = inks.iter().filter(|ink| (1..255).contains(*ink)).count();
            let mut sorted = inks.clone();
            sorted.sort_unstable();
            if end == 0 {
                sorted.reverse();
            }
            assert_eq!(inks, sorted, "{animate}");
            assert_eq!(inks[29], end, "{animate}");
            assert!(if animate { steps > 8 } else { steps == 0 }, "{inks:?}");
            assert!(ctx.read_response(id.with(0usize)).is_none());
        }
        let wait = Instant::now();
        while frame(true, animate, None).1 < Duration::from_secs(1) {
            assert!(wait.elapsed() < Duration::from_secs(30));
        }
    }
    for _ in 0..2 {
        frame(false, true, None);
    }
    let button = ctx.read_response(id).unwrap().rect.center();
    assert!(button.x < 1000.);
    for n in 0..30 {
        frame(false, true, (n == 0).then_some(button));
    }
    for _ in 0..30 {
        assert_eq!(frame(true, true, None).0, None);
    }
}

#[test]
fn delete_question_mentions_kept_passages() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let mut ids = vec![];
    for title in ["Other", "Quiet Garden"] {
        fs::write(&path, STORY.replace("Quiet Garden", title)).unwrap();
        ids.push(lib.import(&path).unwrap());
    }
    lib.update(
        ids[1],
        Change::Passages(vec![Passage {
            start: 14,
            stop: 19,
            words: "First".into(),
            thoughts: vec![],
            kept: 20000,
            seen: 0,
            resting: false,
        }]),
    )
    .unwrap();
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display", "Strong", "SemiBold", "Medium", "Regular", "Icons",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    for (n, id) in ids.into_iter().enumerate() {
        app.dialog = Dialog::Delete(id, "Book".into());
        let mut said = false;
        for _ in 0..3 {
            let out = ctx.run(RawInput::default(), |ctx| app.update(ctx, &mut frame));
            said = out.shapes.iter().any(|s| {
                matches!(&s.shape, Shape::Text(t) if t.galley.text().contains("the passages you kept from this book"))
            });
        }
        assert_eq!(said, n == 1);
    }
}

#[test]
fn notebook_groups_passages_and_opens_books_without_moving_the_place() {
    use eframe::App as _;
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let late = "SELECT strftime('%H%M%S','now','localtime')>='235950'";
    if lib.db.query_row(late, [], |r| r.get(0)).unwrap() {
        std::thread::sleep(Duration::from_secs(12));
    }
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
    let mut ids = vec![];
    for n in 0..3 {
        let path = home.path().join("test.fb2");
        let story = STORY.replace("Quiet Garden", &format!("Book {n}"));
        fs::write(
            &path,
            story.replace("First", &"<p>Garden text and more words</p>".repeat(90)),
        )
        .unwrap();
        ids.push(lib.import(&path).unwrap());
    }
    for n in [2, 0, 1] {
        lib.update(ids[n], Change::Open).unwrap();
        lib.update(ids[n], Change::Position(900, -5., 0.45))
            .unwrap();
    }
    let passage = |start: usize, words: &str, thoughts: &[(i64, &str)], resting: bool| Passage {
        start,
        stop: start + 20,
        words: words.into(),
        thoughts: thoughts.iter().map(|t| (t.0, t.1.to_owned())).collect(),
        kept: today - 500,
        seen: 0,
        resting,
    };
    lib.update(
        ids[0],
        Change::Passages(vec![
            passage(400, "Later words", &[], false),
            passage(
                30,
                "Earlier words",
                &[(today - 400, "Old view"), (today - 1, "New view")],
                false,
            ),
        ]),
    )
    .unwrap();
    let other = passage(60, "Other words", &[(today, "First view")], true);
    lib.update(ids[1], Change::Passages(vec![other])).unwrap();
    let place = |app: &App| {
        let lib = app.lib.as_ref().unwrap();
        let rows: Vec<(i64, i64, f64, f64, f64)> = lib
            .db
            .prepare("SELECT id,anchor,shift,progress,opened FROM books ORDER BY id")
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        (rows, lib.books.iter().map(|b| b.id).collect::<Vec<_>>())
    };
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
        "Inter",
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
        let mut texts: Vec<(Rect, String)> = ctx
            .run(input, |ctx| app.update(ctx, &mut frame))
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((
                    Rect::from_min_size(t.pos, t.galley.size()),
                    t.galley.text().to_owned(),
                )),
                _ => None,
            })
            .collect();
        texts.sort_by(|a, b| {
            (a.0.top(), a.0.left())
                .partial_cmp(&(b.0.top(), b.0.left()))
                .unwrap()
        });
        texts
    };
    let mut click = |app: &mut App, name: &str| {
        let at = run(app, vec![])
            .into_iter()
            .find(|t| t.1 == name)
            .unwrap_or_else(|| panic!("{name}"))
            .0
            .center();
        for _ in 0..30 {
            run(app, vec![Event::PointerMoved(at)]);
        }
        for pressed in [true, false] {
            let event = Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            run(app, vec![event]);
        }
        app.fade.clear();
        run(app, vec![])
    };
    let escape = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let saved = place(&app);
    assert_eq!(saved.1, [ids[1], ids[0], ids[2]]);
    let page = click(&mut app, "Notebook");
    let words: Vec<&str> = page
        .iter()
        .filter(|t| t.0.top() >= 96.)
        .map(|t| t.1.as_str())
        .collect();
    assert_eq!(
        words,
        [
            "Book 1",
            "Анна Рид",
            "Other words",
            "Today",
            "·",
            "Resting",
            "First view",
            "Book 0",
            "Анна Рид",
            "Earlier words",
            "Yesterday",
            "New view",
            "Later words",
        ]
    );
    for (name, id) in [
        ("Later words", ids[0]),
        ("New view", ids[0]),
        ("Other words", ids[1]),
    ] {
        click(&mut app, name);
        assert_eq!(app.reader.as_ref().map(|r| r.id), Some(id), "{name}");
        assert_eq!(place(&app), saved);
        app.fade.clear();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events: vec![escape.clone()],
            ..Default::default()
        };
        let mut frame = eframe::Frame::_new_kittest();
        let _ = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        assert!(app.reader.is_none() && app.notebook.is_some());
        assert_eq!(place(&app), saved);
    }
    app.fade.clear();
    let shelf = click(&mut app, "Library");
    assert!(app.notebook.is_none());
    assert!(shelf.iter().any(|t| t.1 == "Library Folder…"));
    assert_eq!(place(&app), saved);
}

#[test]
fn notebook_menu_and_clicks_do_one_thing_at_a_time() {
    use eframe::App as _;
    use library::Passage;
    let mut frame = eframe::Frame::_new_kittest();
    for dots in [false, true] {
        for (row, label) in [
            (0, "Open in Book"),
            (0, "Reflect"),
            (0, "Copy"),
            (0, "Let It Rest"),
            (1, "Let It Rest"),
            (0, "Remove Passage…"),
            (1, "Remove Passage"),
            (2, "Let It Return"),
            (0, ""),
            (0, "Escape"),
        ] {
            let home = tempdir().unwrap();
            let root = tempdir().unwrap();
            let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
            for n in 0..5 {
                let path = home.path().join("test.fb2");
                fs::write(&path, STORY.replace("Quiet Garden", &format!("Book {n}"))).unwrap();
                let id = lib.import(&path).unwrap();
                let order = 4 - n;
                lib.update(
                    id,
                    Change::Passages(vec![Passage {
                        start: 3,
                        stop: 12,
                        words: format!("Words {order}"),
                        thoughts: vec![(20000, "A thought".to_owned()); usize::from(order == 0)],
                        kept: 20000,
                        seen: 0,
                        resting: order == 2,
                    }]),
                )
                .unwrap();
            }
            let ids: Vec<i64> = lib.books.iter().map(|b| b.id).collect();
            let before: Vec<Passage> = lib.books.iter().map(|b| b.passages[0].clone()).collect();
            let title = lib.books[row].title.clone();
            assert_eq!(before[row].words, format!("Words {row}"));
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
            app.notebook = Some(Notebook::new());
            let ctx = Context::default();
            let mut fonts = FontDefinitions::default();
            for name in [
                "Display",
                "Strong",
                "SemiBold",
                "Medium",
                "Icons",
                "Inter",
                "Regular",
                "Bold",
                "Italic",
                "BoldItalic",
            ] {
                let family = fonts.families[&FontFamily::Proportional].clone();
                fonts.families.insert(FontFamily::Name(name.into()), family);
            }
            ctx.set_fonts(fonts);
            let mut run = |app: &mut App, events: Vec<Event>| {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                    focused: true,
                    events,
                    ..Default::default()
                };
                ctx.run(input, |ctx| app.update(ctx, &mut frame))
            };
            let find = |out: &FullOutput, name: &str| {
                out.shapes.iter().rev().find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == name => {
                        Some(Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    _ => None,
                })
            };
            let click = |at: Pos2, button, pressed| Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            };
            run(&mut app, vec![]);
            let out = run(&mut app, vec![]);
            let words = find(&out, &format!("Words {row}")).unwrap();
            let at = if dots {
                pos2(590. + 380. - 29., words.top() + 10.)
            } else {
                words.center()
            };
            let button = if dots {
                PointerButton::Primary
            } else {
                PointerButton::Secondary
            };
            run(&mut app, vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                run(&mut app, vec![click(at, button, pressed)]);
            }
            run(&mut app, vec![]);
            let out = run(&mut app, vec![]);
            assert!(Popup::is_any_open(&ctx) && app.reader.is_none());
            let escape = Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let mut copied = vec![];
            let rules = |out: &FullOutput| -> Vec<f32> {
                out.shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Rect(r) if r.rect.width() == 3. => Some(r.rect.top()),
                        _ => None,
                    })
                    .collect()
            };
            let start = rules(&out);
            let foot = |out: &FullOutput| {
                out.shapes.iter().find_map(|s| match &s.shape {
                    Shape::Rect(r)
                        if r.rect.width() == 760. && r.rect.contains(pos2(400., start[row])) =>
                    {
                        Some(r.rect.bottom())
                    }
                    _ => None,
                })
            };
            let edge = foot(&out).unwrap();
            if label == "Escape" {
                run(&mut app, vec![escape.clone()]);
            } else {
                let at = if label.is_empty() {
                    find(&out, "Words 3").unwrap().center() + vec2(200., 0.)
                } else {
                    find(&out, label)
                        .unwrap_or_else(|| panic!("{label}"))
                        .center()
                };
                run(&mut app, vec![Event::PointerMoved(at)]);
                for pressed in [true, false] {
                    let out = run(&mut app, vec![click(at, PointerButton::Primary, pressed)]);
                    for command in out.platform_output.commands {
                        if let OutputCommand::CopyText(text) = command {
                            copied.push(text);
                        }
                    }
                }
                if label.is_empty() {
                    for pressed in [true, false] {
                        run(&mut app, vec![click(at, PointerButton::Primary, pressed)]);
                    }
                    assert!(app.reader.is_none(), "second half of a double click");
                    for _ in 0..40 {
                        run(&mut app, vec![]);
                    }
                    assert!(app.reader.is_none() && app.notebook.is_some());
                    for pressed in [true, false] {
                        run(&mut app, vec![click(at, PointerButton::Primary, pressed)]);
                    }
                    assert_eq!(app.reader.as_ref().map(|r| r.id), Some(ids[3]));
                    continue;
                }
            }
            let out = run(&mut app, vec![]);
            let faint = |out: &FullOutput| {
                out.shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == "Resting" => Some(t.opacity_factor),
                        _ => None,
                    })
                    .fold(1., f32::min)
            };
            assert_eq!(faint(&out) < 0.5, label == "Let It Rest", "{label}");
            if label.starts_with("Let It") {
                assert!((foot(&out).unwrap() - edge).abs() < 14., "{label} {row}");
            }
            let mut path = vec![rules(&out)];
            assert!(!Popup::is_any_open(&ctx), "{label}");
            assert!(app.notebook.is_some(), "{label}");
            assert_eq!(
                app.reader.as_ref().map(|r| r.id),
                (label == "Open in Book").then_some(ids[row]),
                "{label}"
            );
            assert_eq!(
                app.note.as_ref().map(|n| (n.book, n.start)),
                (label == "Reflect").then_some((ids[row], 3)),
                "{label}"
            );
            assert_eq!(
                copied,
                if label == "Copy" {
                    vec![format!("Words {row}\n- {title}")]
                } else {
                    vec![]
                }
            );
            assert_eq!(
                matches!(app.dialog, Dialog::Remove(id, 3) if id == ids[row]),
                label == "Remove Passage…",
                "{label}"
            );
            let lib = app.lib.as_ref().unwrap();
            for (n, id) in ids.iter().enumerate() {
                let book = lib.books.iter().find(|b| b.id == *id).unwrap();
                let mut wanted = vec![before[n].clone()];
                if n == row && label.starts_with("Let It") {
                    wanted[0].resting = label == "Let It Rest";
                }
                if n == row && label == "Remove Passage" {
                    wanted.clear();
                }
                assert_eq!(book.passages, wanted, "{label} {n}");
            }
            if label.starts_with("Let It") {
                assert!(app.fade.is_empty(), "{label}");
                while app.notebook.as_ref().unwrap().slide.is_some() {
                    std::thread::sleep(Duration::from_millis(5));
                    path.push(rules(&run(&mut app, vec![])));
                }
                let travel = match row {
                    0 => 0.,
                    1 => 28.,
                    _ => -28.,
                };
                assert!(path.iter().all(|p| p.len() == start.len()));
                for n in 0..start.len() {
                    let goal = start[n] + if n > row { travel } else { 0. };
                    assert!((path.last().unwrap()[n] - goal).abs() < 0.01);
                    assert!((path[0][n] - start[n]).abs() < 14., "{path:?}");
                    let mut before = start[n];
                    for step in &path {
                        assert!((step[n] - before) * travel >= -0.01, "{path:?}");
                        before = step[n];
                    }
                }
                let out = run(&mut app, vec![]);
                assert_eq!(faint(&out), 1.);
                let resting = out
                    .shapes
                    .iter()
                    .filter(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Resting"));
                assert_eq!(resting.count(), if label == "Let It Rest" { 2 } else { 0 });
            }
            if label == "Escape" {
                run(&mut app, vec![escape]);
                assert!(app.notebook.is_none());
            }
        }
    }
}

#[test]
fn empty_notebook_says_how_to_keep_a_passage() {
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
    app.launch = Entrance::DURATION;
    app.updates = Some(UpdateCheck {
        available: None,
        failed: None,
    });
    app.notebook = Some(Notebook::new());
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display", "Strong", "SemiBold", "Medium", "Icons", "Inter", "Regular",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    for size in [vec2(560., 440.), vec2(1180., 800.), vec2(2048., 1100.)] {
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let at = screen.center();
        for events in [
            vec![Event::PointerMoved(at)],
            vec![
                Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0., -5.),
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
            vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        ] {
            let input = RawInput {
                screen_rect: Some(screen),
                focused: true,
                events,
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
            for text in [
                "Notebook",
                "No Passages Yet",
                "Select text in a book, then press H to keep it.",
            ] {
                let place = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == text => {
                            Some(Rect::from_min_size(t.pos, t.galley.size()))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{text}"));
                assert!(screen.shrink(8.).contains_rect(place), "{text} {size}");
                assert!(text == "Notebook" || (place.center().x - at.x).abs() < 2.);
                assert_eq!(text == "Notebook", place.top() < 96.);
            }
        }
        assert!(app.reader.is_none() && app.note.is_none() && app.notebook.is_some());
    }
}

#[test]
fn notebook_scrolls_by_wheel_keys_and_bar_within_its_limits() {
    use eframe::App as _;
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let list = (0..60)
        .map(|n| Passage {
            start: n * 100,
            stop: n * 100 + 50,
            words: format!("Words {n}"),
            thoughts: vec![],
            kept: 20000,
            seen: 0,
            resting: false,
        })
        .collect();
    lib.update(id, Change::Passages(list)).unwrap();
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
    app.notebook = Some(Notebook::new());
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display", "Strong", "SemiBold", "Medium", "Icons", "Inter", "Regular",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let mut run = |app: &mut App, events: Vec<Event>| {
        app.notebook.as_mut().unwrap().at -= Duration::from_millis(40);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.update(ctx, &mut frame))
    };
    let mut settle = |app: &mut App, events: Vec<Event>| {
        run(app, events);
        for _ in 0..200 {
            run(app, vec![]);
            if !app.notebook.as_ref().unwrap().scroll.4 {
                break;
            }
        }
        let out = run(app, vec![]);
        let (place, .., moving) = app.notebook.as_ref().unwrap().scroll;
        assert!(!moving);
        let last = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Words 59" => Some(t.pos.y + t.galley.size().y),
            _ => None,
        });
        (place, last)
    };
    let key = |key, times: usize, modifiers| -> Vec<Event> {
        (0..=times)
            .map(|n| Event::Key {
                key,
                physical_key: None,
                pressed: n < times,
                repeat: false,
                modifiers,
            })
            .collect()
    };
    let wheel = |unit, y| Event::MouseWheel {
        unit,
        delta: vec2(0., y),
        modifiers: Modifiers::NONE,
    };
    let none = Modifiers::NONE;
    settle(&mut app, vec![]);
    let rows = &app.notebook.as_ref().unwrap().rows;
    let content = rows.last().map(|r| r.2 + r.3).unwrap() + 40.;
    let most = content - 704.;
    assert!(most > 2000.);
    assert_eq!(settle(&mut app, key(Key::ArrowUp, 1, none)).0, 0.);
    assert_eq!(
        settle(&mut app, vec![wheel(MouseWheelUnit::Line, -1.)]).0,
        0.,
        "the pointer is elsewhere"
    );
    settle(&mut app, vec![Event::PointerMoved(pos2(500., 400.))]);
    assert_eq!(
        settle(&mut app, vec![wheel(MouseWheelUnit::Line, -1.)]).0,
        144.
    );
    assert_eq!(
        settle(&mut app, vec![wheel(MouseWheelUnit::Point, 44.)]).0,
        100.
    );
    let mut expected = 100.;
    for (events, step) in [
        (key(Key::ArrowDown, 1, none), 90.),
        (key(Key::ArrowDown, 3, none), 150.),
        (key(Key::ArrowUp, 1, none), -90.),
        (key(Key::PageDown, 1, none), 624.),
        (key(Key::PageDown, 5, none), 624.),
        (key(Key::PageUp, 1, none), -624.),
        (key(Key::Space, 1, none), 624.),
        (key(Key::Space, 1, Modifiers::SHIFT), -624.),
        (key(Key::PageUp, 1, none), -624.),
        (key(Key::ArrowDown, 1, Modifiers::CTRL), 0.),
        (key(Key::H, 1, none), 0.),
    ] {
        expected += step;
        let place = settle(&mut app, events.clone()).0;
        assert!((place - expected).abs() < 0.01, "{events:?} {place}");
    }
    let (place, last) = settle(&mut app, key(Key::End, 1, none));
    assert!((place - most).abs() < 0.6);
    assert!((800. - 40. - 14. - last.unwrap()).abs() < 2., "{last:?}");
    for events in [
        vec![wheel(MouseWheelUnit::Line, -50.)],
        key(Key::PageDown, 1, none),
    ] {
        assert!((settle(&mut app, events).0 - most).abs() < 0.6);
    }
    let up = vec![wheel(MouseWheelUnit::Line, 500.)];
    assert_eq!(settle(&mut app, up).0, 0.);
    settle(&mut app, key(Key::End, 1, none));
    assert_eq!(settle(&mut app, key(Key::Home, 1, none)).0, 0.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let low = pos2(1171., 700.);
    settle(&mut app, vec![Event::PointerMoved(low)]);
    settle(&mut app, vec![button(low, true)]);
    let (place, _) = settle(&mut app, vec![button(low, false)]);
    assert!((place - 704.).abs() < 0.6, "{place}");
    settle(&mut app, key(Key::Home, 1, none));
    let grip = pos2(1171., 110.);
    for event in [
        Event::PointerMoved(grip),
        button(grip, true),
        Event::PointerMoved(pos2(1171., 200.)),
    ] {
        settle(&mut app, vec![event]);
    }
    let (place, _) = settle(&mut app, vec![Event::PointerMoved(pos2(1171., 300.))]);
    let room = 698. - 698. * 704. / content;
    assert!((place - 190. / room * most).abs() < 1., "{place}");
    settle(&mut app, vec![Event::PointerMoved(pos2(1171., 2000.))]);
    let (place, _) = settle(&mut app, vec![button(pos2(1171., 2000.), false)]);
    assert!((place - most).abs() < 0.6, "{place}");
    assert!(app.notebook.as_ref().unwrap().grip.is_none());
    assert!(app.reader.is_none());
    settle(&mut app, key(Key::Home, 1, none));
    app.error = "Something went wrong".into();
    settle(&mut app, vec![]);
    assert_eq!(settle(&mut app, key(Key::End, 1, none)).0, 0.);
    let blocked = vec![wheel(MouseWheelUnit::Line, -9.)];
    assert_eq!(settle(&mut app, blocked).0, 0.);
}

#[test]
fn notebook_rows_match_their_measured_heights_and_glide_exactly() {
    use eframe::App as _;
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    for n in 0..4 {
        let path = home.path().join("test.fb2");
        let title = format!("Book {n} {}", "with a very long name ".repeat(n * 4));
        fs::write(&path, STORY.replace("Quiet Garden", title.trim())).unwrap();
        let id = lib.import(&path).unwrap();
        let list = (0..5)
            .map(|k| Passage {
                start: k * 9000,
                stop: k * 9000 + 50,
                words: format!("Row {n}{k} {}\nand more", "slow words ".repeat(k * k * 30)),
                thoughts: vec![(20000, "quiet thoughts ".repeat(1 + k * 20)); k % 3],
                kept: 20000,
                seen: 0,
                resting: k % 2 == 1,
            })
            .collect();
        lib.update(id, Change::Passages(list)).unwrap();
    }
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
        "Display", "Strong", "SemiBold", "Medium", "Icons", "Inter", "Regular",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    for (width, ratio) in [
        (560., 1.),
        (560., 1.25),
        (760., 1.5),
        (1180., 1.),
        (1180., 1.75),
        (2048., 1.25),
    ] {
        app.notebook = Some(Notebook::new());
        let mut checked = std::collections::BTreeSet::new();
        for frames in 0..400 {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
                focused: true,
                ..Default::default()
            };
            input
                .viewports
                .entry(ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ratio);
            let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
            let notebook = app.notebook.as_mut().unwrap();
            let place = notebook.scroll.0;
            let rows = &notebook.rows;
            assert_eq!(rows.len(), 4 * 6);
            assert!(rows.windows(2).all(|w| w[0].2 + w[0].3 <= w[1].2));
            let texts: Vec<Rect> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) if s.clip_rect.top() > 90. => {
                        Some(Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    _ => None,
                })
                .collect();
            if frames > 0 {
                for (n, row) in rows.iter().enumerate() {
                    let top = 96. + row.2 - place;
                    if top < 95.9 || top + row.3 > 799. {
                        continue;
                    }
                    let inside: Vec<_> = texts
                        .iter()
                        .filter(|t| t.top() >= top - 1. && t.top() < top + row.3)
                        .collect();
                    let first = inside.iter().map(|t| t.top()).fold(f32::MAX, f32::min);
                    let last = inside.iter().map(|t| t.bottom()).fold(0., f32::max);
                    let foot = if row.1.is_some() { 14. } else { 6. };
                    assert!((first - top - 14.).abs() < 1.5, "{width} {ratio} {n}");
                    assert!(
                        (top + row.3 - foot - last).abs() < 1.5,
                        "{width} {ratio} {n}"
                    );
                    checked.insert(n);
                }
                let content = rows.last().map(|r| r.2 + r.3).unwrap() + 40.;
                if place >= content - 704. - 1. {
                    break;
                }
                let next = ((place + 90.) * ratio).round() / ratio;
                notebook.scroll = (next, next, next, next, false);
            }
        }
        assert_eq!(checked.len(), 4 * 6, "{width} {ratio}");
        let notebook = app.notebook.as_mut().unwrap();
        notebook.scroll = (40., 340., 40., 40., true);
        notebook.pull = 14.;
        let mut offsets = vec![];
        for _ in 0..60 {
            app.notebook.as_mut().unwrap().at = Instant::now() + Duration::from_secs(60);
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
                focused: true,
                ..Default::default()
            };
            input
                .viewports
                .entry(ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ratio);
            let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
            let (place, .., moving) = app.notebook.as_ref().unwrap().scroll;
            let exact = (96. + app.notebook.as_ref().unwrap().rows[1].2 - place) * ratio;
            if !moving || exact.fract() < 0.05 || exact.fract() > 0.95 {
                continue;
            }
            let glyphs = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Mesh(m) if s.clip_rect.top() > 90. && m.vertices.len() > 40 => {
                        m.vertices.iter().map(|v| v.pos.y).min_by(f32::total_cmp)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert!(glyphs.len() > 2, "{width} {ratio}");
            offsets.push(glyphs.iter().map(|y| y + place).collect::<Vec<_>>());
        }
        assert!(offsets.len() > 30, "{width} {ratio}");
        for pair in offsets.windows(2) {
            for y in &pair[0] {
                let shift = pair[1]
                    .iter()
                    .map(|n| (n - y).abs())
                    .fold(f32::MAX, f32::min);
                assert!(shift < 0.02 || shift > 5., "{width} {ratio} {shift}");
            }
        }
    }
}

#[test]
fn notebook_view_stays_put_when_passages_change() {
    use eframe::App as _;
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let mut ids = vec![];
    for n in 0..3 {
        let path = home.path().join("test.fb2");
        let story = STORY.replace("Quiet Garden", &format!("Book {n}"));
        fs::write(
            &path,
            story.replace("First", &"<p>Garden text and more words</p>".repeat(90)),
        )
        .unwrap();
        let id = lib.import(&path).unwrap();
        ids.push(id);
        let list = (0..20)
            .map(|k| Passage {
                start: k * 100,
                stop: k * 100 + 50,
                words: format!("Row {n} {k} {}", "slow words ".repeat(12 + k)),
                thoughts: vec![],
                kept: 20000,
                seen: 0,
                resting: false,
            })
            .collect();
        lib.update(id, Change::Passages(list)).unwrap();
    }
    ids.reverse();
    assert_eq!(lib.books.iter().map(|b| b.id).collect::<Vec<_>>(), ids);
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
    app.notebook = Some(Notebook::new());
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display",
        "Strong",
        "SemiBold",
        "Medium",
        "Icons",
        "Inter",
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
    let mut run = |app: &mut App, width: f32, events: Vec<Event>| {
        app.fade.clear();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        let mut rows: Vec<(String, f32)> = ctx
            .run(input, |ctx| app.update(ctx, &mut frame))
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with("Row") => Some((
                    t.galley
                        .text()
                        .split_whitespace()
                        .take(3)
                        .collect::<Vec<_>>()
                        .join(" "),
                    t.pos.y,
                )),
                _ => None,
            })
            .collect();
        rows.sort_by(|a, b| a.1.total_cmp(&b.1));
        rows
    };
    run(&mut app, 1180., vec![]);
    run(&mut app, 1180., vec![]);
    let notebook = app.notebook.as_mut().unwrap();
    let place = (notebook.rows[24].2 + 20.).round();
    notebook.scroll = (place, place, place, place, false);
    let before = run(&mut app, 1180., vec![]);
    assert_eq!(before[0].0, "Row 1 2");
    let lib = app.lib.as_mut().unwrap();
    let mut list = lib.books[0].passages.clone();
    list.remove(3);
    list[5].resting = true;
    list[9].thoughts.push((20001, "A longer view".into()));
    lib.update(ids[0], Change::Passages(list)).unwrap();
    assert_eq!(run(&mut app, 1180., vec![]), before);
    let lib = app.lib.as_mut().unwrap();
    let mut list = lib.books[1].passages.clone();
    list.remove(4);
    lib.update(ids[1], Change::Passages(list)).unwrap();
    let after = run(&mut app, 1180., vec![]);
    assert_eq!(after[..2], before[..2]);
    assert_eq!(after[2].0, "Row 1 5");
    assert_eq!(after[2].1, before[2].1);
    for width in [700., 1500., 1180.] {
        let narrow = run(&mut app, width, vec![]);
        assert_eq!(narrow[0].0, before[0].0, "{width}");
        assert!((narrow[0].1 - before[0].1).abs() < 1.);
    }
    let notebook = app.notebook.as_mut().unwrap();
    let header = notebook
        .rows
        .iter()
        .rposition(|r| r.0 == 1 && r.1.is_none());
    let place = (notebook.rows[header.unwrap()].2 - 60.).round();
    notebook.scroll = (place, place, place, place, false);
    for reordered in [false, true] {
        let view = run(&mut app, 1180., vec![]);
        assert_eq!(view[0].0, "Row 2 19");
        let row = view[2].clone();
        assert!(row.0.starts_with("Row 1"), "{view:?}");
        let at = pos2(500., row.1 + 10.);
        for _ in 0..30 {
            run(&mut app, 1180., vec![Event::PointerMoved(at)]);
        }
        let view = run(&mut app, 1180., vec![]);
        for pressed in [true, false] {
            let event = Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            run(&mut app, 1180., vec![event]);
        }
        assert_eq!(app.reader.as_ref().map(|r| r.id), Some(ids[1]));
        run(&mut app, 1180., vec![]);
        let lib = app.lib.as_mut().unwrap();
        if reordered {
            lib.update(ids[1], Change::Open).unwrap();
            assert_eq!(lib.books[0].id, ids[1]);
        }
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        run(&mut app, 1180., vec![escape]);
        assert!(app.reader.is_none());
        let back = run(&mut app, 1180., vec![]);
        if reordered {
            let same = back.iter().find(|r| r.0 == row.0);
            assert!((same.unwrap().1 - row.1).abs() <= 61.);
        } else {
            assert_eq!(back, view);
        }
    }
    let lib = app.lib.as_mut().unwrap();
    for id in &ids[..2] {
        lib.update(*id, Change::Passages(vec![])).unwrap();
    }
    let list = lib.books.iter().find(|b| b.id == ids[2]).unwrap().passages[..2].to_vec();
    lib.update(ids[2], Change::Passages(list)).unwrap();
    let left = run(&mut app, 1180., vec![]);
    assert_eq!(left.len(), 2);
    assert_eq!(app.notebook.as_ref().unwrap().scroll.0, 0.);
}

#[test]
fn long_notebooks_lay_out_only_the_rows_in_view() {
    use eframe::App as _;
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let list = (0..1000)
        .map(|n| Passage {
            start: n * 100,
            stop: n * 100 + 50,
            words: format!("Words {n} {}", "that go on ".repeat(40)),
            thoughts: vec![(20000, "A thought".into())],
            kept: 20000,
            seen: 0,
            resting: false,
        })
        .collect();
    lib.update(id, Change::Passages(list)).unwrap();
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
    app.notebook = Some(Notebook::new());
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display", "Strong", "SemiBold", "Medium", "Icons", "Inter", "Regular",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let mut measured = 0;
    for step in 0..60 {
        if step > 3 {
            let place = step as f32 * 2000.;
            app.notebook.as_mut().unwrap().scroll = (place, place, place, place, false);
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        let rows = out
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().starts_with("Words")))
            .count();
        assert!((2..14).contains(&rows), "{step} {rows}");
        if step > 3 {
            let cached = ctx.fonts(|f| f.num_galleys_in_cache());
            measured = measured.max(cached);
        }
    }
    assert!(measured < 200, "{measured}");
    assert_eq!(app.notebook.as_ref().unwrap().rows.len(), 1001);
}

#[test]
fn notebook_rows_answer_the_pointer_and_ignore_drags() {
    use eframe::App as _;
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let list = (0..40)
        .map(|n| Passage {
            start: n * 100,
            stop: n * 100 + 50,
            words: format!("Words {n}"),
            thoughts: vec![],
            kept: 20000,
            seen: 0,
            resting: false,
        })
        .collect();
    lib.update(id, Change::Passages(list)).unwrap();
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
    app.notebook = Some(Notebook::new());
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display",
        "Strong",
        "SemiBold",
        "Medium",
        "Icons",
        "Inter",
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
        let mut state = (CursorIcon::Default, 0, false, false);
        for n in 0..12 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                focused: true,
                events: if n == 0 { events.clone() } else { vec![] },
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
            state = (out.platform_output.cursor_icon, 0, false, false);
            for shape in &out.shapes {
                match &shape.shape {
                    Shape::Circle(_) => state.1 += 1,
                    Shape::Rect(r) if r.rect.width() == 760. => state.2 = true,
                    Shape::Rect(r) if r.rect.min.y == 95. && r.rect.height() == 1. => {
                        state.3 = true
                    }
                    _ => {}
                }
            }
        }
        state
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let row = pos2(400., 195.);
    let calm = (CursorIcon::Default, 0, false, false);
    let hand = (CursorIcon::PointingHand, 3, true, false);
    assert_eq!(run(&mut app, vec![]), calm);
    assert_eq!(run(&mut app, vec![Event::PointerMoved(row)]), hand);
    let gap = pos2(400., 130.);
    assert_eq!(run(&mut app, vec![Event::PointerMoved(gap)]), calm);
    run(&mut app, vec![Event::PointerMoved(row)]);
    run(&mut app, vec![button(row, true)]);
    let far = row + vec2(120., 4.);
    run(&mut app, vec![Event::PointerMoved(far)]);
    run(&mut app, vec![button(far, false)]);
    assert!(app.reader.is_none(), "a drag across the words");
    run(&mut app, vec![Event::PointerMoved(pos2(400., 90.))]);
    app.notebook.as_mut().unwrap().scroll = (92., 92., 92., 92., false);
    assert_eq!(run(&mut app, vec![]), (CursorIcon::Default, 0, false, true));
    for at in [pos2(400., 90.), pos2(400., 94.)] {
        run(&mut app, vec![Event::PointerMoved(at)]);
        run(&mut app, vec![button(at, true)]);
        run(&mut app, vec![button(at, false)]);
        assert!(app.reader.is_none(), "a row behind the header");
    }
    let at = pos2(400., 110.);
    run(&mut app, vec![Event::PointerMoved(at)]);
    run(&mut app, vec![button(at, true)]);
    run(&mut app, vec![button(at, false)]);
    assert_eq!(app.reader.as_ref().map(|r| r.id), Some(id));
}

#[test]
fn thoughts_are_saved_on_every_way_out() {
    use crate::library::Passage;
    use eframe::App as _;
    let mut frame = eframe::Frame::_new_kittest();
    for way in [
        "Done",
        "escape",
        "outside",
        "wheel",
        "enter",
        "pause",
        "window",
        "Library",
        "page escape",
        "page enter",
    ] {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        fs::write(
            &path,
            STORY.replace("First", &"<p>Garden text and more words</p>".repeat(60)),
        )
        .unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
        let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
        let passage = Passage {
            start: 12,
            stop: 23,
            words: "Garden text".into(),
            thoughts: vec![(today - 40, "I rush.".into())],
            kept: today - 40,
            seen: 0,
            resting: false,
        };
        lib.update(id, Change::Passages(vec![passage])).unwrap();
        let reader = Reader::open(&mut lib, id).unwrap();
        let mut app = App::new(
            home.path().into(),
            Some(lib),
            Appearance::default(),
            Dialog::None,
            String::new(),
        );
        if !["Library", "page escape", "page enter"].contains(&way) {
            app.reader = Some(reader);
        }
        app.launch = Entrance::DURATION;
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
        let mut run = |app: &mut App, close: bool, events: Vec<Event>| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                focused: true,
                events,
                ..Default::default()
            };
            if close {
                let port = input.viewports.entry(ViewportId::ROOT).or_default();
                port.events.push(ViewportEvent::Close);
            }
            ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes
        };
        run(&mut app, false, vec![]);
        app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
        for _ in 0..3 {
            run(&mut app, false, vec![]);
        }
        let shapes = run(&mut app, false, vec![Event::Text("Slower now".into())]);
        assert!(app.note.as_ref().unwrap().typed.is_some(), "{way}");
        let stored = app.lib.as_ref().unwrap().books[0].passages[0].clone();
        assert_eq!(stored.thoughts.len(), 1, "{way}");
        let escape = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: if key == Key::Enter {
                Modifiers::CTRL
            } else {
                Modifiers::NONE
            },
        };
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let far = pos2(1100., 600.);
        match way {
            "Done" | "Library" => {
                let at = shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == way => {
                            Some(t.pos + t.galley.size() / 2.)
                        }
                        _ => None,
                    })
                    .unwrap();
                run(&mut app, false, vec![Event::PointerMoved(at)]);
                run(&mut app, false, vec![press(at, true)]);
                assert!(app.note.is_some(), "{way}");
                run(&mut app, false, vec![press(at, false)]);
            }
            "outside" => {
                run(&mut app, false, vec![Event::PointerMoved(far)]);
                run(&mut app, false, vec![press(far, true)]);
            }
            "wheel" => {
                std::thread::sleep(Duration::from_millis(320));
                run(&mut app, false, vec![Event::PointerMoved(far)]);
                let wheel = Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0., -1.),
                    modifiers: Modifiers::NONE,
                };
                run(&mut app, false, vec![wheel]);
            }
            "pause" => {
                let typed = app.note.as_ref().unwrap().typed.unwrap();
                while app.note.as_ref().unwrap().typed.is_some() {
                    assert!(typed.elapsed() < Duration::from_secs(30));
                    std::thread::sleep(Duration::from_millis(20));
                    run(&mut app, false, vec![]);
                }
                assert!(typed.elapsed() >= Duration::from_secs(1));
                let book = &app.lib.as_ref().unwrap().books[0];
                assert_eq!(book.passages[0].thoughts[1].1, "Slower now");
                for (event, saved) in [
                    (Event::Text(" and ".into()), "Slower now and"),
                    (Event::Ime(ImeEvent::Enabled), "Slower now and"),
                    (
                        Event::Ime(ImeEvent::Preedit("ni".into())),
                        "Slower now and ni",
                    ),
                    (
                        Event::Ime(ImeEvent::Commit("你".into())),
                        "Slower now and 你",
                    ),
                    (escape(Key::Home), "Slower now and 你"),
                    (Event::Text("So ".into()), "So Slower now and 你"),
                    (Event::Text("then ".into()), "So then Slower now and 你"),
                ] {
                    run(&mut app, false, vec![event]);
                    let note = app.note.as_mut().unwrap();
                    note.typed = Instant::now().checked_sub(Duration::from_secs(1));
                    run(&mut app, false, vec![]);
                    let book = &app.lib.as_ref().unwrap().books[0];
                    assert_eq!(book.passages[0].thoughts[1].1, saved);
                }
                run(&mut app, false, vec![escape(Key::Escape)]);
            }
            "window" => {
                run(&mut app, true, vec![Event::Text("!".into())]);
            }
            "enter" | "page enter" => {
                run(&mut app, false, vec![escape(Key::Enter)]);
            }
            _ => {
                run(&mut app, false, vec![escape(Key::Escape)]);
            }
        }
        assert_eq!(app.note.is_some(), way == "window", "{way}");
        assert_eq!(
            app.reader.is_none(),
            way.contains("age") || way == "Library"
        );
        assert!(app.error.is_empty(), "{way}: {}", app.error);
        let words = match way {
            "pause" => "So then Slower now and 你",
            "window" => "Slower now!",
            _ => "Slower now",
        };
        let expected = vec![
            (today - 40, "I rush.".to_owned()),
            (today, words.to_owned()),
        ];
        let lib = app.lib.take().unwrap();
        let meta = Connection::open(lib.books[0].dir.join("metadata.db")).unwrap();
        drop(lib);
        let text: String = meta
            .query_row("SELECT thoughts FROM passages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Vec<(i64, String)>>(&text).unwrap(),
            expected,
            "{way}"
        );
        drop(meta);
        let lib = Library::open(home.path(), root.path(), None, true).unwrap();
        assert_eq!(lib.books[0].passages[0].thoughts, expected, "{way}");
    }
}

#[test]
fn thoughts_keep_their_days_and_continue_today() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let late = "SELECT strftime('%H%M%S','now','localtime')>='235950'";
    if lib.db.query_row(late, [], |r| r.get(0)).unwrap() {
        std::thread::sleep(Duration::from_secs(12));
    }
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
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
        "Display", "Inter", "Strong", "SemiBold", "Medium", "Icons", "Regular",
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
        let shapes = ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes;
        shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let key = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let typed = |text: &str| Event::Text(text.into());
    let day = |n: i64, text: &str| (n, text.to_owned());
    for (before, keys, after) in [
        (
            vec![day(today - 40, "Old"), day(today, "Once")],
            vec![typed(" more")],
            vec![day(today - 40, "Old"), day(today, "Once more")],
        ),
        (
            vec![day(today - 40, "Old"), day(today - 1, "Newer")],
            vec![
                key(Key::Tab, Modifiers::SHIFT),
                key(Key::Tab, Modifiers::SHIFT),
                typed("er"),
                key(Key::Tab, Modifiers::NONE),
                typed("!"),
            ],
            vec![day(today - 40, "Older"), day(today - 1, "Newer!")],
        ),
        (
            vec![day(today - 40, "Old"), day(today, "Once")],
            vec![
                key(Key::Tab, Modifiers::NONE),
                key(
                    Key::A,
                    Modifiers {
                        ctrl: true,
                        command: true,
                        ..Default::default()
                    },
                ),
                key(Key::Backspace, Modifiers::NONE),
                key(Key::Tab, Modifiers::NONE),
                typed(" "),
                key(Key::Enter, Modifiers::NONE),
                typed("Второй день"),
            ],
            vec![day(today, "Once \nВторой день")],
        ),
        (
            vec![day(today, "Morning"), day(today, "Noon")],
            vec![typed(" ")],
            vec![day(today, "Morning"), day(today, "Noon")],
        ),
        (
            vec![day(today, "Only")],
            vec![
                key(
                    Key::A,
                    Modifiers {
                        ctrl: true,
                        command: true,
                        ..Default::default()
                    },
                ),
                key(Key::Delete, Modifiers::NONE),
            ],
            vec![],
        ),
    ] {
        let passage = Passage {
            start: 12,
            stop: 24,
            words: "First & last".into(),
            thoughts: before,
            kept: today - 40,
            seen: 0,
            resting: false,
        };
        let lib = app.lib.as_mut().unwrap();
        lib.update(id, Change::Passages(vec![passage])).unwrap();
        app.note = Note::new(lib, id, 12);
        for _ in 0..3 {
            run(&mut app, vec![]);
        }
        let shown = app.note.as_ref().unwrap().thoughts.clone();
        let command = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        run(&mut app, vec![key(Key::Z, command)]);
        assert_eq!(app.note.as_ref().unwrap().thoughts, shown);
        for event in keys {
            run(&mut app, vec![event]);
            run(&mut app, vec![]);
        }
        run(&mut app, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(app.note.is_none());
        let book = &app.lib.as_ref().unwrap().books[0];
        assert_eq!(book.passages[0].thoughts, after);
    }
    let passage = Passage {
        start: 12,
        stop: 24,
        words: "First & last".into(),
        thoughts: vec![],
        kept: today - 40,
        seen: 0,
        resting: false,
    };
    let lib = app.lib.as_mut().unwrap();
    lib.update(id, Change::Passages(vec![passage])).unwrap();
    app.note = Note::new(lib, id, 12);
    let shown = run(&mut app, vec![]);
    assert!(shown.iter().any(|t| t == "What do you think now?"));
    assert!(!shown.iter().any(|t| t == "Today"));
    app.day = (today + 1, Some(Instant::now()));
    run(&mut app, vec![]);
    assert_eq!(app.note.as_ref().unwrap().thoughts, [day(today + 1, "")]);
    run(&mut app, vec![typed("Late")]);
    app.day = (today + 2, Some(Instant::now()));
    let shown = run(&mut app, vec![]);
    assert!(shown.iter().any(|t| t == "Yesterday") && shown.iter().any(|t| t == "Today"));
    run(&mut app, vec![typed(" evening")]);
    assert_eq!(
        app.note.as_ref().unwrap().thoughts,
        [day(today + 1, "Late evening"), day(today + 2, "")]
    );
    run(&mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    let book = &app.lib.as_ref().unwrap().books[0];
    assert_eq!(book.passages[0].thoughts, [day(today + 1, "Late evening")]);
}

#[test]
fn thought_card_stays_beside_its_passage() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let line = |n: usize| {
        format!("Garden {n:02} grows slowly beside the wall and the well where nobody hurries.")
    };
    let body: String = (0..60).map(|n| format!("<p>{}</p>", line(n))).collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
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
    for name in [
        "Display",
        "Inter",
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
    let long = line(0).chars().count() + 1;
    for (from, to, skip, side) in [
        (1, 1, 0, "below"),
        (6, 6, 0, "below"),
        (3, 3, 70, "below"),
        (10, 10, 0, "above"),
        (0, 40, 0, "inside"),
        (1, 1, 0, "full"),
    ] {
        let start = 12 + from * long + skip;
        let passage = Passage {
            start,
            stop: 12 + to * long + long - 1,
            words: line(from),
            thoughts: if side == "full" {
                (100..112)
                    .map(|n| (n, format!("Old {n} {}", line(0))))
                    .collect()
            } else {
                vec![]
            },
            kept: 0,
            seen: 0,
            resting: false,
        };
        let lib = app.lib.as_mut().unwrap();
        lib.update(id, Change::Passages(vec![passage])).unwrap();
        app.reader = Some(Reader::open(lib, id).unwrap());
        app.note = None;
        let mut screen = Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.));
        let mut spot = None;
        let mut run = |app: &mut App, screen: Rect, events: Vec<Event>| {
            std::thread::sleep(Duration::from_millis(4));
            app.reader.as_mut().unwrap().spot = spot;
            let input = RawInput {
                screen_rect: Some(screen),
                focused: true,
                events,
                ..Default::default()
            };
            let shapes = ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes;
            spot = None;
            let words = app.note.as_ref().map(|n| n.thoughts[0].1.as_str());
            let mut hidden = false;
            let mut seen = f32::MIN;
            let mut old = f32::MAX;
            for shape in &shapes {
                let Shape::Text(t) = &shape.shape else {
                    continue;
                };
                if let Some(n) = t.galley.text().strip_prefix("Garden ")
                    && let Ok(n) = n[..2].parse::<usize>()
                    && (from..=to).contains(&n)
                {
                    let mut area = Rect::from_min_size(t.pos, t.galley.size());
                    if skip > 0 {
                        let at = t.galley.pos_from_cursor(text::CCursor::new(skip));
                        area.min.x = t.pos.x + at.left();
                    }
                    spot = Some(spot.map_or(area, |s: Rect| s.union(area)));
                }
                if words.is_some_and(|w| w.len() > 9 && w == t.galley.text()) {
                    let end = t.pos.y + t.galley.size().y;
                    seen = seen.max(end.min(shape.clip_rect.bottom()));
                    hidden = seen < end - 0.5;
                }
                if t.galley.text().starts_with("Old 111") {
                    old = t.pos.y;
                }
            }
            let card = shapes.iter().find_map(|s| match &s.shape {
                Shape::Vec(list) => list.iter().find_map(|s| match s {
                    Shape::Rect(r) if r.corner_radius == 14.into() && r.stroke.width == 1. => {
                        Some(r.rect)
                    }
                    _ => None,
                }),
                _ => None,
            });
            let caret = shapes.iter().any(|s| match &s.shape {
                Shape::LineSegment { points, .. } => {
                    points[0].x == points[1].x
                        && s.clip_rect.width() < 400.
                        && s.clip_rect.contains(points[0].lerp(points[1], 0.5))
                }
                _ => false,
            });
            let place = app.reader.as_ref().unwrap().spot;
            (card, place, caret, hidden, seen, old)
        };
        for _ in 0..3 {
            run(&mut app, screen, vec![]);
        }
        app.reader.as_mut().unwrap().think = Some(start);
        for _ in 0..4 {
            run(&mut app, screen, vec![]);
        }
        let (first, place, caret, .., old) = run(&mut app, screen, vec![]);
        let first = first.unwrap();
        if side == "full" {
            let mut faded = caret;
            for _ in 0..24 {
                faded |= run(&mut app, screen, vec![]).2;
            }
            assert!((first.height() - 480.).abs() < 0.1, "{first}");
            assert!(faded, "{first} {old}");
            assert!((first.top()..first.bottom() - 60.).contains(&old), "{old}");
            let back = Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::SHIFT,
            };
            for _ in 0..9 {
                run(&mut app, screen, vec![back.clone()]);
                run(&mut app, screen, vec![]);
            }
            for _ in 0..24 {
                run(&mut app, screen, vec![]);
            }
            run(&mut app, screen, vec![Event::Text("!".into())]);
            let (_, _, caret, .., old) = run(&mut app, screen, vec![]);
            assert!(caret && old > first.bottom(), "{old}");
            assert!(app.note.as_ref().unwrap().thoughts[3].1.ends_with('!'));
            continue;
        }
        let mut last = first;
        let words = Event::Paste("one quiet line after another ".into());
        let flood = Event::Paste("slow ".repeat(900));
        let clear = [
            Event::Key {
                key: Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers {
                    ctrl: true,
                    command: true,
                    ..Default::default()
                },
            },
            Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        ];
        for step in 0..70 {
            let events = match step {
                0..8 => vec![words.clone()],
                8 => vec![flood.clone()],
                60 => clear.to_vec(),
                _ => vec![],
            };
            let (card, spot, caret, hidden, seen, _) = run(&mut app, screen, events);
            let (card, spot) = (card.unwrap(), spot.unwrap());
            assert!(!hidden || card.height() > 230., "{side} {step} {card}");
            assert!(seen < card.bottom() - 50., "{side} {step} {card} {seen}");
            assert!((card.width() - 360.).abs() < 0.1);
            assert!(
                card.top() >= 55. && card.bottom() <= 773.,
                "{side} {step} {card}"
            );
            assert!(card.left() >= 16. && card.right() <= 1164., "{side} {card}");
            assert!(card.height() <= 480.5, "{side} {step} {card}");
            let left = spot.left().min(804.);
            assert!((card.left() - left).abs() < 1., "{side} {card} {spot}");
            assert_eq!(left == 804., skip > 0, "{spot}");
            match side {
                "below" => {
                    assert!(
                        (card.top() - spot.bottom() - 12.).abs() < 1.5,
                        "{step} {card}"
                    );
                    assert_eq!(card.top(), first.top(), "{step}");
                }
                "above" => {
                    assert!(
                        (spot.top() - card.bottom() - 12.).abs() < 1.5,
                        "{step} {card}"
                    );
                    assert!(
                        (card.bottom() - first.bottom()).abs() < 1.1,
                        "{step} {card}"
                    );
                }
                _ => {}
            }
            if step == 7 {
                assert!(card.height() > first.height() + 100., "{side} {card}");
            }
            if step == 36 {
                assert!(card.height() > 220. && caret, "{side} {card} {caret}");
            }
            if step == 65 {
                assert!((card.height() - first.height()).abs() < 1., "{side} {card}");
            }
            last = card;
        }
        assert_eq!(place.is_some(), side.len() > 1);
        if side == "above" {
            screen.max.y = 1500.;
            for _ in 0..4 {
                run(&mut app, screen, vec![]);
            }
            let (card, spot, ..) = run(&mut app, screen, vec![]);
            let gap = card.unwrap().top() - spot.unwrap().bottom();
            assert!((gap - 12.).abs() < 1.5, "{last} {gap}");
            screen.max = pos2(420., 420.);
            for _ in 0..4 {
                run(&mut app, screen, vec![]);
            }
            let card = run(&mut app, screen, vec![]).0.unwrap();
            assert!(card.left() >= 16. && card.right() <= 404. && card.bottom() <= 393.);
            assert!(card.top() >= 55., "{card}");
        }
    }
}

#[test]
fn page_rests_under_a_thought_and_wakes_after_it() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let line = |n: usize| format!("Garden {n:02} grows slowly beside the wall and the well.");
    let body: String = (0..60).map(|n| format!("<p>{}</p>", line(n))).collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let long = line(0).chars().count() + 1;
    let start = 12 + long;
    let passage = Passage {
        start,
        stop: start + long - 1,
        words: line(1),
        thoughts: vec![],
        kept: 0,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage])).unwrap();
    let reader = Reader::open(&mut lib, id).unwrap();
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    app.reader = Some(reader);
    app.launch = Entrance::DURATION;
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
        std::thread::sleep(Duration::from_millis(4));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        let place = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with("Garden 09") => {
                Some(t.pos + vec2(20., t.galley.size().y / 2.))
            }
            _ => None,
        });
        let copied = out.platform_output.commands.iter().find_map(|c| match c {
            OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        });
        (place, copied)
    };
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let wheel = || Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0., -1.),
        modifiers: Modifiers::NONE,
    };
    for _ in 0..3 {
        run(&mut app, vec![]);
    }
    let far = run(&mut app, vec![]).0.unwrap();
    app.reader.as_mut().unwrap().think = Some(start);
    for _ in 0..4 {
        run(&mut app, vec![]);
    }
    assert!(app.note.is_some());
    assert_eq!(app.reader.as_ref().unwrap().noted, Some(start));
    run(&mut app, vec![Event::PointerMoved(far)]);
    let opened = app.note.as_ref().unwrap().opened;
    run(&mut app, vec![wheel()]);
    if app.note.is_none() {
        assert!(opened.elapsed() > Duration::from_millis(300));
        app.reader.as_mut().unwrap().think = Some(start);
        for _ in 0..4 {
            run(&mut app, vec![]);
        }
    }
    for event in [
        key(Key::PageDown),
        key(Key::ArrowDown),
        key(Key::ArrowRight),
        key(Key::End),
        key(Key::Space),
        Event::Zoom(1.4),
        Event::Copy,
    ] {
        assert_eq!(run(&mut app, vec![event]).1, None);
    }
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(500) {
        assert_eq!(run(&mut app, vec![]).0, Some(far));
    }
    let reader = app.reader.as_ref().unwrap();
    assert!(reader.dictionary.word.is_empty() && app.note.is_some());
    assert_eq!(app.look.zoom, Appearance::default().zoom);
    run(&mut app, vec![press(far, true)]);
    assert!(app.note.is_none() && app.reader.as_ref().unwrap().noted.is_none());
    run(&mut app, vec![press(far, false)]);
    assert_eq!(run(&mut app, vec![Event::Copy]), (Some(far), None));
    assert!(app.note.is_none());
    for pressed in [true, false] {
        run(&mut app, vec![press(far, pressed)]);
    }
    assert_eq!(run(&mut app, vec![Event::Copy]).1.unwrap(), "Garden");
    app.reader.as_mut().unwrap().think = Some(start);
    for _ in 0..6 {
        run(&mut app, vec![]);
    }
    while app.note.as_ref().unwrap().opened.elapsed() < Duration::from_millis(400) {
        run(&mut app, vec![]);
    }
    run(&mut app, vec![wheel()]);
    assert!(app.note.is_none());
    for _ in 0..3 {
        assert_eq!(run(&mut app, vec![]).0, Some(far));
    }
    run(&mut app, vec![wheel()]);
    let began = Instant::now();
    let moved = loop {
        if let Some(place) = run(&mut app, vec![]).0.filter(|p| *p != far) {
            break place;
        }
        assert!(began.elapsed() < Duration::from_secs(30));
    };
    assert!(moved.y < far.y - 20., "{moved}");
    app.reader.as_mut().unwrap().think = Some(start);
    for _ in 0..4 {
        run(&mut app, vec![]);
    }
    run(&mut app, vec![key(Key::Escape)]);
    assert!(app.note.is_none() && app.reader.is_some());
    run(&mut app, vec![key(Key::PageDown)]);
    for _ in 0..60 {
        run(&mut app, vec![]);
    }
    let after = run(&mut app, vec![]).0;
    assert!(after.is_none_or(|p| p.y < moved.y - 100.), "{after:?}");
    for _ in 0..30 {
        run(&mut app, vec![]);
    }
    for pressed in [true, false] {
        run(
            &mut app,
            vec![Event::PointerMoved(far), press(far, pressed)],
        );
    }
    let began = Instant::now();
    app.reader.as_mut().unwrap().think = Some(start);
    run(&mut app, vec![]);
    for pressed in [true, false] {
        run(&mut app, vec![press(far, pressed)]);
    }
    assert!(app.note.is_some() || began.elapsed() > Duration::from_millis(350));
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(450) {
        run(&mut app, vec![]);
    }
    run(&mut app, vec![press(far, true)]);
    assert!(app.note.is_none());
    run(&mut app, vec![press(far, false)]);
    app.reader.as_mut().unwrap().think = Some(start);
    for _ in 0..4 {
        run(&mut app, vec![]);
    }
    assert!(app.note.is_some());
    let lib = app.lib.as_mut().unwrap();
    lib.update(id, Change::Passages(vec![])).unwrap();
    run(&mut app, vec![]);
    assert!(app.note.is_none() && app.error.is_empty());
}

#[test]
fn dialogs_take_the_keyboard_and_give_a_thought_back() {
    use crate::library::Passage;
    use eframe::App as _;
    let mut frame = eframe::Frame::_new_kittest();
    for reading in [true, false] {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        fs::write(&path, STORY).unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
        let passage = Passage {
            start: 12,
            stop: 24,
            words: "First & last".into(),
            thoughts: vec![(9000, "Old".into())],
            kept: 9000,
            seen: 0,
            resting: false,
        };
        lib.update(id, Change::Passages(vec![passage])).unwrap();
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
        app.launch = Entrance::DURATION;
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
        let mut run = |app: &mut App, close: bool, events: Vec<Event>| {
            std::thread::sleep(Duration::from_millis(4));
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                focused: true,
                events,
                ..Default::default()
            };
            if close {
                let port = input.viewports.entry(ViewportId::ROOT).or_default();
                port.events.push(ViewportEvent::Close);
            }
            let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
            let texts: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => {
                        Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.))
                    }
                    _ => None,
                })
                .collect();
            let commands = out.viewport_output[&ViewportId::ROOT].commands.clone();
            (texts, commands)
        };
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let typed = |text: &str| vec![Event::Text(text.into())];
        run(&mut app, false, vec![]);
        if reading {
            app.reader = Some(reader);
            run(&mut app, false, vec![]);
            app.reader.as_mut().unwrap().think = Some(12);
        } else {
            app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
        }
        for _ in 0..4 {
            run(&mut app, false, vec![]);
        }
        run(&mut app, false, typed("One"));
        fs::rename(&meta, &away).unwrap();
        for way in ["pause", "leave", "close", "visit"] {
            if way == "visit" {
                if reading {
                    continue;
                }
                let texts = run(&mut app, false, vec![]).0;
                let at = texts.iter().find(|t| t.0 == "Open in Book").unwrap().1;
                run(&mut app, false, vec![Event::PointerMoved(at)]);
                run(&mut app, false, vec![press(at, true)]);
                run(&mut app, false, vec![press(at, false)]);
            }
            let note = app.note.as_mut().unwrap();
            assert_eq!(note.thoughts.last().unwrap().1, "One", "{way}");
            if way == "pause" {
                note.typed = Instant::now().checked_sub(Duration::from_secs(1));
            }
            let events = if way == "leave" {
                vec![key(Key::Escape)]
            } else {
                vec![]
            };
            let commands = if way == "visit" {
                vec![]
            } else {
                run(&mut app, way == "close", events).1
            };
            assert_eq!(
                commands.contains(&ViewportCommand::CancelClose),
                way == "close"
            );
            assert!(!app.error.is_empty() && matches!(app.dialog, Dialog::Leave(_)));
            for event in ["lost", "words"] {
                run(&mut app, false, typed(event));
            }
            let texts = run(&mut app, false, vec![]).0;
            assert!(texts.iter().any(|t| t.0 == "Couldn’t save your thought"));
            let close = if way == "leave" {
                Key::Enter
            } else {
                Key::Escape
            };
            run(&mut app, false, vec![key(close)]);
            assert!(app.error.is_empty() && matches!(app.dialog, Dialog::None));
            for _ in 0..3 {
                run(&mut app, false, vec![]);
            }
            assert_eq!(app.note.as_ref().unwrap().thoughts[1].1, "One", "{way}");
            assert_eq!(app.reader.is_some(), reading);
        }
        fs::rename(&away, &meta).unwrap();
        run(&mut app, false, typed(" more"));
        assert_eq!(app.note.as_ref().unwrap().thoughts[1].1, "One more");
        if !reading {
            run(&mut app, false, vec![key(Key::Escape)]);
            assert!(app.note.is_none() && app.error.is_empty());
            let book = &app.lib.as_ref().unwrap().books[0];
            assert_eq!(book.passages[0].thoughts[1].1, "One more");
            continue;
        }
        for agree in ["Cancel", "Remove"] {
            for label in ["Remove Passage…", agree] {
                let texts = run(&mut app, false, vec![]).0;
                let at = texts.iter().find(|t| t.0 == label).unwrap().1;
                run(&mut app, false, vec![Event::PointerMoved(at)]);
                for pressed in [true, false] {
                    run(&mut app, false, vec![press(at, pressed)]);
                }
                if label == "Remove Passage…" {
                    assert!(matches!(app.dialog, Dialog::Remove(_, 12)));
                    for _ in 0..4 {
                        run(&mut app, false, typed("lost"));
                        for (_, shown) in app.shown.values_mut() {
                            *shown -= Duration::from_secs(1);
                        }
                    }
                    assert_eq!(app.note.as_ref().unwrap().thoughts[1].1, "One more");
                }
            }
            for _ in 0..3 {
                run(&mut app, false, vec![]);
            }
            assert!(matches!(app.dialog, Dialog::None));
            assert_eq!(app.note.is_some(), agree == "Cancel");
            if agree == "Cancel" {
                run(&mut app, false, typed("!"));
                let note = app.note.as_mut().unwrap();
                assert_eq!(note.thoughts[1].1, "One more!");
                note.thoughts[1].1 = "One more".into();
            }
        }
        assert!(app.reader.as_ref().unwrap().noted.is_none());
        let lib = app.lib.as_ref().unwrap();
        assert!(lib.books[0].passages.is_empty());
        for db in [lib.folder.join("library.db"), meta] {
            let db = Connection::open(db).unwrap();
            let count: i64 = db
                .query_row("SELECT count(*) FROM passages", [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 0);
        }
        run(&mut app, false, vec![key(Key::Escape)]);
        assert!(app.reader.is_none());
    }
}

#[test]
fn reflection_page_rests_returns_and_opens_the_passage() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let line = |n: usize| format!("Garden {n:02} grows slowly beside the wall and the well.");
    let body: String = (0..90).map(|n| format!("<p>{}</p>", line(n))).collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let late = "SELECT strftime('%H%M%S','now','localtime')>='235950'";
    if lib.db.query_row(late, [], |r| r.get(0)).unwrap() {
        std::thread::sleep(Duration::from_secs(12));
    }
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
    let long = line(0).chars().count() + 1;
    let start = 12 + 60 * long;
    let passage = Passage {
        start,
        stop: start + long - 1,
        words: line(60),
        thoughts: vec![(today - 1, "Old".into())],
        kept: today - 1,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage.clone()]))
        .unwrap();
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
        "Inter",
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
        std::thread::sleep(Duration::from_millis(4));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        let shapes = ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes;
        shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    run(&mut app, vec![]);
    app.note = Note::new(app.lib.as_ref().unwrap(), id, start);
    for _ in 0..3 {
        run(&mut app, vec![]);
    }
    let texts = run(&mut app, vec![Event::Text("New".into())]);
    for expected in [
        &line(60),
        "Quiet Garden  ·  Анна Рид",
        "Kept yesterday",
        "Yesterday",
        "Old",
        "Today",
        "New",
    ] {
        assert!(texts.iter().any(|t| t.0 == expected), "{expected}");
    }
    for (label, resting) in [("Let It Rest", true), ("Let It Return", false)] {
        let quiet = "Resting. It stays in your Notebook.";
        let texts = run(&mut app, vec![]);
        assert_eq!(texts.iter().any(|t| t.0 == quiet), !resting, "{label}");
        let at = texts.iter().find(|t| t.0 == label).unwrap().1;
        run(&mut app, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run(&mut app, vec![press(at, pressed)]);
        }
        let texts = run(&mut app, vec![]);
        assert_eq!(texts.iter().any(|t| t.0 == quiet), resting, "{label}");
        assert!(!texts.iter().any(|t| t.0 == label));
        let lib = app.lib.as_ref().unwrap();
        let kept = &lib.books[0].passages[0];
        assert_eq!(kept.resting, resting);
        assert_eq!(kept.thoughts[1], (today, "New".to_owned()));
        let stored: bool = lib
            .db
            .query_row("SELECT resting FROM passages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(stored, resting);
        for _ in 0..25 {
            run(&mut app, vec![]);
        }
        assert!(app.note.is_some());
    }
    run(&mut app, vec![Event::Text("er".into())]);
    let texts = run(&mut app, vec![]);
    let at = texts.iter().find(|t| t.0 == "Open in Book").unwrap().1;
    app.note = None;
    for _ in 0..25 {
        run(&mut app, vec![]);
    }
    let away = pos2(at.x, 790.);
    run(&mut app, vec![Event::PointerMoved(away)]);
    run(&mut app, vec![Event::PointerMoved(at), press(at, true)]);
    app.reader = None;
    app.fade.clear();
    app.note = Note::new(app.lib.as_ref().unwrap(), id, start);
    app.note.as_mut().unwrap().thoughts[1].1 = "Newer".into();
    run(
        &mut app,
        vec![Event::PointerMoved(away), press(away, false)],
    );
    for pressed in [true, false, true, false] {
        run(&mut app, vec![Event::PointerMoved(at), press(at, pressed)]);
        if pressed {
            assert!(app.reader.is_none());
        } else if app.reader.is_some() {
            break;
        }
    }
    let texts = run(&mut app, vec![]);
    let reader = app.reader.as_ref().unwrap();
    assert!(reader.id == id && app.note.is_none());
    let place = texts.iter().find(|t| t.0 == line(60)).unwrap().1;
    assert!(place.y > 48. && place.y < 760., "{place}");
    let kept = &app.lib.as_ref().unwrap().books[0].passages[0];
    assert_eq!(kept.thoughts[1].1, "Newer");
    app.reader = None;
    for delete in [false, true] {
        app.note = Note::new(app.lib.as_ref().unwrap(), id, start);
        for _ in 0..3 {
            run(&mut app, vec![]);
        }
        assert!(app.note.is_some());
        let lib = app.lib.as_mut().unwrap();
        if delete {
            lib.remove(id).unwrap();
        } else {
            lib.update(id, Change::Passages(vec![])).unwrap();
        }
        let texts = run(&mut app, vec![]);
        assert!(app.note.is_none() && !texts.iter().any(|t| t.0 == line(60)));
        assert!(app.error.is_empty(), "{}", app.error);
        if !delete {
            let lib = app.lib.as_mut().unwrap();
            assert!(lib.books[0].passages.is_empty());
            lib.update(id, Change::Passages(vec![passage.clone()]))
                .unwrap();
        }
    }
}

#[test]
fn second_click_of_a_pair_never_presses_the_reflection_page() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let passage = Passage {
        start: 12,
        stop: 24,
        words: "First & last".into(),
        thoughts: vec![],
        kept: 9000,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage])).unwrap();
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
        "Inter",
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
        let shapes = ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes;
        shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for (label, reading) in [
        ("Open in Book", false),
        ("Let It Rest", false),
        ("Done", true),
        ("Remove Passage", true),
    ] {
        let lib = app.lib.as_mut().unwrap();
        app.reader = reading.then(|| Reader::open(lib, id).unwrap());
        run(&mut app, vec![]);
        app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
        for _ in 0..3 {
            run(&mut app, vec![]);
        }
        let texts = run(&mut app, vec![]);
        let at = texts.iter().find(|t| t.0 == label).unwrap().1;
        assert!(!reading || (720. ..736.).contains(&at.y), "{at}");
        for click in 0..3 {
            if click != 1 {
                for _ in 0..40 {
                    run(&mut app, vec![]);
                }
            }
            for pressed in [true, false] {
                let press = Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                run(&mut app, vec![Event::PointerMoved(at), press]);
                if click == 0 && pressed {
                    app.note = None;
                }
            }
            if click == 0 {
                if !reading {
                    app.reader = None;
                }
                app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
                run(&mut app, vec![]);
                run(&mut app, vec![]);
            }
            let kept = app.lib.as_ref().unwrap().books[0].passages.first();
            let done = match label {
                "Open in Book" => app.reader.is_some(),
                "Let It Rest" => kept.unwrap().resting,
                "Done" => app.note.is_none(),
                _ => kept.is_none(),
            };
            assert_eq!(done, click == 2, "{label} {click}");
        }
        app.reader = None;
        app.note = None;
    }
}

#[test]
fn escape_closes_the_menu_then_the_thought() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let passage = Passage {
        start: 12,
        stop: 24,
        words: "First & last".into(),
        thoughts: vec![(9000, "Old words".into())],
        kept: 9000,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage])).unwrap();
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
        "Inter",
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
    let mut run = |app: &mut App, full: bool, events: Vec<Event>| {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        let port = input.viewports.entry(ViewportId::ROOT).or_default();
        port.fullscreen = Some(full);
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        let old = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Old words" => Some(t.pos + t.galley.size() / 2.),
            _ => None,
        });
        let commands = &out.viewport_output[&ViewportId::ROOT].commands;
        (old, commands.contains(&ViewportCommand::Fullscreen(false)))
    };
    let escape = || Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    for (reading, full) in [(true, false), (true, true), (false, false), (false, true)] {
        let lib = app.lib.as_mut().unwrap();
        app.reader = reading.then(|| Reader::open(lib, id).unwrap());
        run(&mut app, full, vec![]);
        if reading {
            app.reader.as_mut().unwrap().think = Some(12);
        } else {
            app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
        }
        for _ in 0..4 {
            run(&mut app, full, vec![]);
        }
        let at = run(&mut app, full, vec![]).0.unwrap();
        run(&mut app, full, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let press = Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            run(&mut app, full, vec![press]);
        }
        for _ in 0..3 {
            run(&mut app, full, vec![]);
        }
        assert!(Popup::is_any_open(&ctx), "{reading} {full}");
        assert!(!run(&mut app, full, vec![escape()]).1);
        run(&mut app, full, vec![]);
        assert!(!Popup::is_any_open(&ctx) && app.note.is_some());
        let far = pos2(900., 700.);
        for (pos, button) in [
            (at, PointerButton::Secondary),
            (far, PointerButton::Primary),
        ] {
            run(&mut app, full, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                let press = Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                run(&mut app, full, vec![press]);
            }
            for _ in 0..3 {
                run(&mut app, full, vec![]);
            }
            assert_eq!(Popup::is_any_open(&ctx), pos == at);
            assert!(app.note.is_some(), "{reading} {full}");
        }
        run(&mut app, full, vec![Event::Text("!".into())]);
        assert!(app.note.as_ref().unwrap().thoughts[0].1.contains('!'));
        let left = run(&mut app, full, vec![escape()]).1;
        if full && !reading {
            assert!(left && app.note.is_some());
            run(&mut app, false, vec![escape()]);
        } else {
            assert!(!left);
        }
        assert!(app.note.is_none() && app.reader.is_some() == reading);
        if reading {
            run(&mut app, full, vec![]);
            assert_eq!(run(&mut app, full, vec![escape()]).1, full);
            assert_eq!(app.reader.is_some(), full);
        }
        app.reader = None;
        let lib = app.lib.as_mut().unwrap();
        let mut list = lib.books[0].passages.clone();
        assert!(list[0].thoughts[0].1.contains('!'));
        list[0].thoughts[0].1 = "Old words".into();
        lib.update(id, Change::Passages(list)).unwrap();
        run(&mut app, false, vec![]);
    }
}

#[test]
fn thought_field_menu_undo_and_shortcut_letter() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let late = "SELECT strftime('%H%M%S','now','localtime')>='235950'";
    if lib.db.query_row(late, [], |r| r.get(0)).unwrap() {
        std::thread::sleep(Duration::from_secs(12));
    }
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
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
        "Inter",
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
    let mut time = 0.;
    let mut run = |app: &mut App, wait: f64, events: Vec<Event>| {
        time += wait + 0.02;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            time: Some(time),
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        let texts: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.)),
                _ => None,
            })
            .collect();
        let mut copied = String::new();
        for command in out.platform_output.commands {
            if let OutputCommand::CopyText(text) = command {
                copied = text;
            }
        }
        let wants = out.viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::RequestPaste);
        (texts, copied, wants)
    };
    let command = Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let key = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let press = |pos, button, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for reading in [true, false] {
        for label in ["Cut", "Copy", "Paste", "Select All"] {
            let passage = Passage {
                start: 12,
                stop: 24,
                words: "First & last".into(),
                thoughts: vec![(9000, "Old words".into()), (today, "New".into())],
                kept: 9000,
                seen: 0,
                resting: false,
            };
            let lib = app.lib.as_mut().unwrap();
            lib.update(id, Change::Passages(vec![passage])).unwrap();
            app.reader = reading.then(|| Reader::open(lib, id).unwrap());
            run(&mut app, 0., vec![]);
            if reading {
                app.reader.as_mut().unwrap().think = Some(12);
            } else {
                app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
            }
            for _ in 0..4 {
                run(&mut app, 0., vec![]);
            }
            run(&mut app, 0., vec![key(Key::Tab, Modifiers::SHIFT)]);
            run(&mut app, 0., vec![]);
            if label != "Select All" {
                run(&mut app, 0., vec![key(Key::A, command)]);
            }
            let texts = run(&mut app, 0., vec![]).0;
            let at = texts.iter().find(|t| t.0 == "Old words").unwrap().1;
            run(&mut app, 1., vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                run(
                    &mut app,
                    0.,
                    vec![press(at, PointerButton::Secondary, pressed)],
                );
            }
            run(&mut app, 0., vec![]);
            let texts = run(&mut app, 0., vec![]).0;
            let at = texts.iter().find(|t| t.0 == label).unwrap().1;
            run(&mut app, 1., vec![Event::PointerMoved(at)]);
            run(&mut app, 0., vec![press(at, PointerButton::Primary, true)]);
            let release = press(at, PointerButton::Primary, false);
            let (_, copied, wants) = run(&mut app, 0., vec![release]);
            let expected = if ["Cut", "Copy"].contains(&label) {
                "Old words"
            } else {
                ""
            };
            assert_eq!(copied, expected, "{label}");
            assert_eq!(wants, label == "Paste");
            run(&mut app, 0., vec![]);
            if label == "Paste" {
                run(&mut app, 0., vec![Event::Paste("Pasted".into())]);
            }
            run(&mut app, 0., vec![Event::Text("+".into())]);
            let thoughts = &app.note.as_ref().unwrap().thoughts;
            let expected = if label == "Paste" { "Pasted+" } else { "+" };
            assert_eq!(thoughts[0].1, expected, "{label} {reading}");
            assert_eq!(thoughts[1].1, "New");
            assert!(app.note.as_ref().unwrap().typed.is_some());
            run(&mut app, 1.5, vec![]);
            run(&mut app, 0., vec![Event::Text("?".into())]);
            run(&mut app, 1.5, vec![]);
            run(&mut app, 0., vec![key(Key::Z, command)]);
            assert_eq!(app.note.as_ref().unwrap().thoughts[0].1, expected);
            run(&mut app, 0., vec![key(Key::Escape, Modifiers::NONE)]);
            assert!(app.note.is_none(), "{label} {reading}");
        }
    }
    let lib = app.lib.as_mut().unwrap();
    let mut list = lib.books[0].passages.clone();
    list[0].thoughts.clear();
    lib.update(id, Change::Passages(list)).unwrap();
    app.reader = Some(Reader::open(lib, id).unwrap());
    run(&mut app, 0., vec![]);
    let letter = |repeat| {
        vec![
            Event::Key {
                key: Key::N,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers: Modifiers::NONE,
            },
            Event::Text("n".into()),
        ]
    };
    app.reader.as_mut().unwrap().think = Some(12);
    run(&mut app, 0., letter(false));
    for _ in 0..12 {
        run(&mut app, 0., letter(true));
    }
    assert_eq!(app.note.as_ref().unwrap().thoughts[0].1, "");
    let release = Event::Key {
        key: Key::N,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    run(&mut app, 0., vec![release.clone()]);
    run(&mut app, 0., letter(false));
    run(&mut app, 0., vec![Event::Text("o".into())]);
    run(&mut app, 0., letter(true));
    assert_eq!(app.note.as_ref().unwrap().thoughts[0].1, "non");
}

#[test]
fn reflection_page_scrolls_as_one_and_follows_the_caret() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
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
        "Display", "Inter", "Strong", "SemiBold", "Medium", "Icons", "Regular",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let mut run = |app: &mut App, wait: u32, mut events: Vec<Event>| {
        let began = Instant::now();
        let mut still = 0;
        for step in 0.. {
            let past = Instant::now().checked_sub(Duration::from_millis(40));
            if let Some(note) = &mut app.note {
                note.at = past.unwrap_or(note.at);
            }
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 600.))),
                focused: true,
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            let shapes = ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes;
            assert!(began.elapsed() < Duration::from_secs(30));
            if wait > 0 && (step < 4 || app.note.as_ref().unwrap().scroll.4) {
                continue;
            }
            let mut texts = vec![];
            let mut caret = None;
            let mut sheet = Rect::NOTHING;
            let mut thumb = Rect::NOTHING;
            for shape in &shapes {
                match &shape.shape {
                    Shape::Text(t) => texts.push((
                        t.galley.text().to_owned(),
                        Rect::from_min_size(t.pos, t.galley.size()),
                    )),
                    Shape::LineSegment { points, stroke }
                        if points[0].x == points[1].x
                            && stroke.color == Color32::from_rgb(58, 47, 37) =>
                    {
                        caret = Some(points[0].lerp(points[1], 0.5));
                    }
                    Shape::Rect(r) if r.fill == Color32::from_rgb(255, 248, 236) => {
                        sheet = r.rect;
                    }
                    Shape::Rect(r) if r.rect.width() == 6. && r.corner_radius == 3.into() => {
                        thumb = r.rect;
                    }
                    _ => {}
                }
            }
            still += 1;
            if caret.is_none() && still < wait {
                continue;
            }
            return (texts, caret, sheet, thumb);
        }
        unreachable!()
    };
    let key = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let view = |caret: Option<Pos2>| caret.is_some_and(|p| (110. ..590.).contains(&p.y));
    let wheel = |y| Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0., y),
        modifiers: Modifiers::NONE,
    };
    for long in [true, false] {
        let words = if long {
            ["Slow words in a long passage. ".repeat(80).trim(); 2].join("\n")
        } else {
            "Slow words".to_owned()
        };
        let first = words.lines().next().unwrap().to_owned();
        let passage = Passage {
            start: 12,
            stop: 24,
            words,
            thoughts: vec![(today - 9, "Old".into())],
            kept: today - 9,
            seen: 0,
            resting: false,
        };
        let lib = app.lib.as_mut().unwrap();
        lib.update(id, Change::Passages(vec![passage])).unwrap();
        app.note = Note::new(lib, id, 12);
        run(&mut app, 1, vec![]);
        let (texts, _, sheet, _) = run(&mut app, 1, vec![]);
        assert_eq!(app.note.as_ref().unwrap().scroll.0, 0.);
        let quote = texts.iter().filter(|t| t.0 == first).collect::<Vec<_>>();
        assert_eq!(quote.len(), 1 + usize::from(long));
        assert!((108. ..140.).contains(&quote[0].1.top()), "{}", quote[0].1);
        if !long {
            let lines = vec![
                Event::Text("One".into()),
                key(Key::Enter, Modifiers::NONE),
                Event::Text("Two".into()),
                key(Key::Enter, Modifiers::NONE),
                Event::Text("Three".into()),
            ];
            let (texts, _, grown, _) = run(&mut app, 0, lines);
            assert!(grown.height() > sheet.height() + 20., "{sheet} {grown}");
            let place = |name: &str| texts.iter().find(|t| t.0 == name).unwrap().1;
            let gap = grown.bottom() - place("One\nTwo\nThree").bottom();
            assert!((gap - 14.).abs() < 1., "{gap}");
            assert!(place("Open in Book").top() > grown.bottom() + 20.);
            continue;
        }
        assert!(quote[1].1.top() > quote[0].1.bottom() + 10.);
        run(&mut app, 1, vec![key(Key::PageDown, Modifiers::NONE)]);
        assert_eq!(app.note.as_ref().unwrap().scroll.0, 436.);
        run(
            &mut app,
            1,
            vec![Event::PointerMoved(pos2(300., 40.)), wheel(-1.)],
        );
        assert_eq!(app.note.as_ref().unwrap().scroll.0, 436.);
        run(
            &mut app,
            1,
            vec![Event::PointerMoved(pos2(300., 300.)), wheel(-1.)],
        );
        assert_eq!(app.note.as_ref().unwrap().scroll.0, 580.);
        run(&mut app, 1, vec![key(Key::PageUp, Modifiers::NONE)]);
        run(&mut app, 1, vec![wheel(3.)]);
        assert_eq!(app.note.as_ref().unwrap().scroll.0, 0.);
        let (texts, caret, sheet, thumb) = run(&mut app, 70, vec![Event::Text("New".into())]);
        assert!(app.note.as_ref().unwrap().scroll.0 > 1000.);
        assert!(view(caret) && sheet.bottom() < 600., "{caret:?} {sheet}");
        assert!(texts.iter().any(|t| t.0 == "Old" && t.1.top() > 96.));
        let (texts, caret, ..) = run(&mut app, 70, vec![key(Key::Tab, Modifiers::SHIFT)]);
        let old = texts.iter().find(|t| t.0 == "Old").unwrap().1;
        assert!(view(caret) && old.y_range().contains(caret.unwrap().y));
        run(&mut app, 1, vec![key(Key::Tab, Modifiers::NONE)]);
        for _ in 0..3 {
            let lines = (0..12).map(|_| key(Key::Enter, Modifiers::NONE)).collect();
            let (_, caret, ..) = run(&mut app, 70, lines);
            assert!(view(caret), "{caret:?}");
        }
        let far = app.note.as_ref().unwrap().scroll.0;
        let command = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let clear = vec![key(Key::A, command), key(Key::Delete, Modifiers::NONE)];
        let (texts, caret, ..) = run(&mut app, 70, clear);
        assert!(view(caret) && app.note.as_ref().unwrap().scroll.0 < far - 500.);
        let open = texts.iter().find(|t| t.0 == "Open in Book").unwrap().1;
        assert!(open.bottom() > 480. && open.bottom() < 600., "{open}");
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert!(thumb.left() == 748. && thumb.height() >= 44., "{thumb}");
        let (.., thumb) = run(&mut app, 1, vec![]);
        let grip = thumb.center();
        run(&mut app, 1, vec![Event::PointerMoved(grip)]);
        run(&mut app, 0, vec![press(grip, true)]);
        run(&mut app, 1, vec![Event::PointerMoved(grip - vec2(0., 60.))]);
        let (.., thumb) = run(&mut app, 1, vec![Event::PointerMoved(pos2(500., 0.))]);
        assert_eq!(app.note.as_ref().unwrap().scroll.0, 0.);
        assert!((thumb.top() - 99.).abs() < 0.1, "{thumb}");
        run(&mut app, 0, vec![press(pos2(500., 0.), false)]);
        let track = pos2(751., 560.);
        run(&mut app, 1, vec![Event::PointerMoved(track)]);
        for pressed in [true, false] {
            run(&mut app, 0, vec![press(track, pressed)]);
        }
        run(&mut app, 1, vec![]);
        assert_eq!(app.note.as_ref().unwrap().scroll.0, 504.);
        let (_, caret, ..) = run(&mut app, 70, vec![Event::Text("Again".into())]);
        assert!(view(caret), "{caret:?}");
        let note = app.note.as_ref().unwrap();
        assert_eq!(note.thoughts.last().unwrap().1, "Again");
    }
}

#[test]
fn kept_passages_are_trimmed_saved_and_restored() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(
        &path,
        STORY.replace(
            "<p>First &amp; <emphasis>last</emphasis>.</p>",
            "<p>Every garden keeps\u{a0}time.</p><empty-line/><p>Slow roots, patient rain.</p><p>Last line here.</p>",
        ),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.db
        .execute(
            "UPDATE books SET content=replace(content,'garden','gar'||char(173)||'den')",
            [],
        )
        .unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let frame = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        time.set(time.get() + 0.01);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        })
    };
    let find = |out: &FullOutput, words: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) => {
                    let text = t.galley.text();
                    let start = text[..text.find(words)?].chars().count();
                    let row = &t.galley.rows[0];
                    let left = t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.);
                    Some(
                        [start, start + words.chars().count()]
                            .map(|n| left + vec2(row.x_offset(n), 0.)),
                    )
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{words}"))
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let key = |key, modifiers| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
            .to_vec()
    };
    let drag = |reader: &mut Reader, lib: &mut Library, from: Pos2, to: Pos2| {
        time.set(time.get() + 1.);
        frame(reader, lib, vec![Event::PointerMoved(from)]);
        frame(reader, lib, vec![button(from, true)]);
        frame(reader, lib, vec![Event::PointerMoved(to)]);
        frame(reader, lib, vec![button(to, false)]);
        frame(reader, lib, vec![])
    };
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
    let page = frame(&mut reader, &mut lib, vec![]);
    let [_, from] = find(&page, "Every");
    let [to, _] = find(&page, "rain");
    let shown = drag(&mut reader, &mut lib, from, to);
    find(&shown, "Add Thought");
    frame(&mut reader, &mut lib, key(Key::H, Modifiers::NONE));
    assert_eq!(reader.think, None);
    let first = lib.books[0].passages.clone();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].start, "Chapter One\nEvery ".chars().count());
    assert_eq!(first[0].words, "garden keeps time.\nSlow roots, patient");
    assert_eq!((first[0].kept, first[0].seen), (today, 0));
    assert!(first[0].thoughts.is_empty() && !first[0].resting);
    let page = frame(&mut reader, &mut lib, vec![]);
    assert!(reader.bar.is_none());
    let version = lib.version;
    let [_, from] = find(&page, "patient");
    let [to, _] = find(&page, "rain");
    drag(&mut reader, &mut lib, from, to);
    assert!(reader.bar.is_none());
    for name in [Key::H, Key::N] {
        frame(&mut reader, &mut lib, key(name, Modifiers::NONE));
    }
    assert_eq!((lib.version, reader.think), (version, None));
    let [from, to] = find(&page, "line here");
    let shown = drag(&mut reader, &mut lib, from, to);
    for modifiers in [Modifiers::SHIFT, Modifiers::CTRL, Modifiers::ALT] {
        frame(&mut reader, &mut lib, key(Key::H, modifiers));
    }
    assert_eq!(lib.version, version);
    let [left, right] = find(&shown, "Keep");
    for pressed in [true, false] {
        let press = button(left.lerp(right, 0.5), pressed);
        frame(&mut reader, &mut lib, vec![press]);
    }
    let kept = lib.books[0].passages.clone();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0], first[0]);
    assert_eq!(kept[1].words, "line here");
    let [from, to] = find(&page, "Chapter");
    let shown = drag(&mut reader, &mut lib, from, to);
    let [left, right] = find(&shown, "Add Thought");
    for pressed in [true, false] {
        let press = button(left.lerp(right, 0.5), pressed);
        frame(&mut reader, &mut lib, vec![press]);
    }
    assert_eq!(reader.think.take(), Some(0));
    let kept = lib.books[0].passages.clone();
    assert_eq!(kept[0].words, "Chapter");
    let meta = Connection::open(lib.books[0].dir.join("metadata.db")).unwrap();
    let words: Vec<String> = meta
        .prepare("SELECT words FROM passages ORDER BY start")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(words, ["Chapter", &kept[1].words, "line here"]);
    drop((meta, lib));
    let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(lib.books[0].passages, kept);
    let mut reader = Reader::open(&mut lib, id).unwrap();
    frame(&mut reader, &mut lib, vec![]);
    frame(&mut reader, &mut lib, key(Key::A, Modifiers::CTRL));
    assert!(reader.bar.is_none());
    frame(&mut reader, &mut lib, key(Key::N, Modifiers::NONE));
    assert_eq!(reader.think, Some(0));
    assert_eq!(lib.books[0].passages.len(), 1);
    assert_eq!(
        lib.books[0].passages[0].words,
        "Chapter One\nEvery garden keeps time.\nSlow roots, patient rain.\nLast line here."
    );
    let mut damaged = lib.books[0].passages.clone();
    damaged[0].stop = 4000;
    lib.update(id, Change::Passages(damaged)).unwrap();
    frame(&mut reader, &mut lib, key(Key::A, Modifiers::CTRL));
    frame(&mut reader, &mut lib, key(Key::H, Modifiers::NONE));
    assert!(lib.books[0].passages[0].stop < 100);
}

#[test]
fn kept_passages_hold_whole_words() {
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(
        &path,
        STORY.replace(
            "<p>First &amp; <emphasis>last</emphasis>.</p>",
            "<p>It is not the years in your life that count.</p><p>Дорога шла через тихий сад.</p><p>We don’t stop on a well-known path.</p><p>Every garden keeps time.</p><p>“Stay,” she said—softly—‘now’ or 'later' - fine.</p><p>園丁沒有日曆她知道季節</p><p>คนสวนไม่มีปฏิทิน</p><p>iPhone手机 정원사는 달력이 없다</p><p>من می\u{200c}خواهم</p><p>Old orchard<sup>12</sup> rests on the 19<sup>th</sup> day.</p>",
        ),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.db
        .execute(
            "UPDATE books SET content=replace(content,'garden','gar'||char(173)||'den')",
            [],
        )
        .unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let frame = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        time.set(time.get() + 0.01);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 900.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        })
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let key = |key| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .to_vec()
    };
    let page = frame(&mut reader, &mut lib, vec![]);
    let find = |words: &str| {
        page.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) => {
                    let text = t.galley.text();
                    let start = text[..text.find(words)?].chars().count();
                    let row = &t.galley.rows[0];
                    let left = t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.);
                    Some(
                        [start, start + words.chars().count()]
                            .map(|n| left + vec2(row.x_offset(n), 0.)),
                    )
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{words}"))
    };
    for (n, (picked, expected)) in [
        ("ars in your lif", "years in your life"),
        ("t the", "not the"),
        ("рога шла чер", "Дорога шла через"),
        ("ти", "тихий"),
        ("on’t st", "don’t stop"),
        ("’", "don’t"),
        ("ell-kno", "well-known"),
        ("know", "well-known"),
        ("en kee", "garden keeps"),
        ("\u{2060}den", "garden"),
        ("tay,” she sai", "Stay,” she said"),
        ("oftl", "softly"),
        ("ow’ o", "now’ or"),
        ("ate", "later"),
        ("r' - fi", "later' - fine"),
        ("有日曆", "有日曆"),
        ("สวน", "สวน"),
        ("hone", "iPhone"),
        ("机", "机"),
        ("원사는 달", "정원사는 달력이"),
        ("خواهم", "می\u{200c}خواهم"),
        ("orch", "orchard"),
        ("2", "12"),
        ("19", "19th"),
    ]
    .into_iter()
    .enumerate()
    {
        lib.update(id, Change::Passages(vec![])).unwrap();
        time.set(time.get() + 1.);
        let [from, to] = find(picked);
        let mut copied = vec![];
        for events in [
            vec![Event::PointerMoved(from)],
            vec![button(from, true)],
            vec![Event::PointerMoved(to + vec2(0., 12.))],
            vec![Event::PointerMoved(to)],
            vec![button(to, false)],
            vec![Event::Copy],
            key(if n % 2 == 0 { Key::H } else { Key::N }),
        ] {
            copied.extend(
                frame(&mut reader, &mut lib, events)
                    .platform_output
                    .commands,
            );
        }
        let plain = picked.replace('\u{2060}', "");
        assert!(
            matches!(&copied[..], [OutputCommand::CopyText(s)] if *s == plain),
            "{picked}: {copied:?}"
        );
        assert_eq!(lib.books[0].passages.len(), 1, "{picked}");
        assert_eq!(lib.books[0].passages[0].words, expected, "{picked}");
        assert_eq!(reader.think.take().is_some(), n % 2 == 1);
    }
    lib.update(id, Change::Passages(vec![])).unwrap();
    time.set(time.get() + 1.);
    let at = find("den keeps")[0] + vec2(4., 0.);
    frame(&mut reader, &mut lib, vec![Event::PointerMoved(at)]);
    for pressed in [true, false, true, false] {
        frame(&mut reader, &mut lib, vec![button(at, pressed)]);
    }
    frame(&mut reader, &mut lib, key(Key::H));
    let whole = lib.books[0].passages[0].clone();
    assert_eq!(whole.words, "garden");
    assert_eq!(whole.stop - whole.start, "gar\u{ad}den".chars().count());
    let start = "Chapter One\nIt is not the ye".chars().count();
    lib.update(
        id,
        Change::Passages(vec![Passage {
            start,
            stop: start + "ars in".chars().count(),
            words: "ars in".into(),
            thoughts: vec![(3, "Earlier.".into())],
            kept: 3,
            seen: 0,
            resting: false,
        }]),
    )
    .unwrap();
    time.set(time.get() + 1.);
    let [from, to] = find("not the ye");
    for events in [
        vec![Event::PointerMoved(from)],
        vec![button(from, true)],
        vec![Event::PointerMoved(to)],
        vec![button(to, false)],
        key(Key::H),
    ] {
        frame(&mut reader, &mut lib, events);
    }
    let merged = &lib.books[0].passages;
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].words, "not the years in");
    assert_eq!((merged[0].kept, merged[0].thoughts.len()), (3, 1));
    time.set(time.get() + 1.);
    let [from, to] = find("the ye");
    for events in [
        vec![Event::PointerMoved(from)],
        vec![button(from, true)],
        vec![Event::PointerMoved(to)],
        vec![button(to, false)],
    ] {
        frame(&mut reader, &mut lib, events);
    }
    let shown = frame(&mut reader, &mut lib, vec![]);
    let at = shown
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Copy" => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
        .unwrap();
    let mut copied = vec![];
    for events in [
        vec![Event::PointerMoved(at)],
        vec![button(at, true)],
        vec![button(at, false)],
    ] {
        copied.extend(
            frame(&mut reader, &mut lib, events)
                .platform_output
                .commands,
        );
    }
    assert!(
        matches!(&copied[..], [OutputCommand::CopyText(s)] if s == "the ye"),
        "{copied:?}"
    );
    lib.update(id, Change::Passages(vec![])).unwrap();
    for (n, picked) in ["園丁沒有日曆", "她知道季節"].into_iter().enumerate() {
        time.set(time.get() + 1.);
        let [from, to] = find(picked);
        for events in [
            vec![Event::PointerMoved(from)],
            vec![button(from, true)],
            vec![Event::PointerMoved(to)],
            vec![button(to, false)],
        ] {
            frame(&mut reader, &mut lib, events);
        }
        for (panel, kept) in [(true, n), (false, n + 1)] {
            reader.panel = panel;
            frame(&mut reader, &mut lib, key(Key::H));
            assert_eq!(lib.books[0].passages.len(), kept, "{picked}");
        }
        let left = frame(&mut reader, &mut lib, vec![Event::Copy]);
        assert!(left.platform_output.commands.is_empty());
    }
}

#[test]
fn kept_passages_merge_without_loss_and_respect_the_limit() {
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..70)
        .map(|n| {
            format!(
                "<p>Paragraph {n} is a calm one, with room for exactly eighty letters in it.</p>"
            )
        })
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace(
            "<p>First &amp; <emphasis>last</emphasis>.</p>",
            &format!("<p>one two three four five six seven eight nine ten</p>{body}"),
        ),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let frame = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        time.set(time.get() + 0.01);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        })
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let key = |key, modifiers| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
            .to_vec()
    };
    let texts = |out: &FullOutput| {
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let page = frame(&mut reader, &mut lib, vec![]);
    let find = |words: &str| {
        page.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) => {
                    let text = t.galley.text();
                    let start = text[..text.find(words)?].chars().count();
                    let row = &t.galley.rows[0];
                    let left = t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.);
                    Some(
                        [start, start + words.chars().count()]
                            .map(|n| left + vec2(row.x_offset(n), 0.)),
                    )
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{words}"))
    };
    let pick = |reader: &mut Reader, lib: &mut Library, words: &str, name: Key| {
        time.set(time.get() + 1.);
        let [from, to] = find(words);
        frame(reader, lib, vec![Event::PointerMoved(from)]);
        frame(reader, lib, vec![button(from, true)]);
        frame(reader, lib, vec![Event::PointerMoved(to)]);
        let shown = frame(reader, lib, vec![button(to, false)]);
        frame(reader, lib, key(name, Modifiers::NONE));
        texts(&shown)
    };
    let late = "SELECT strftime('%H%M%S','now','localtime')>='235950'";
    if lib.db.query_row(late, [], |r| r.get(0)).unwrap() {
        std::thread::sleep(Duration::from_secs(12));
    }
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
    let base = "Chapter One\n".chars().count();
    let line = "one two three four five six seven eight nine ten";
    let passage =
        |words: &str, day: i64, seen: i64, resting: bool, notes: &[(i64, &str)]| Passage {
            start: base + line.find(words).unwrap(),
            stop: base + line.find(words).unwrap() + words.len(),
            words: words.into(),
            thoughts: notes.iter().map(|n| (n.0, n.1.into())).collect(),
            kept: day,
            seen,
            resting,
        };
    let old = vec![
        passage("two three", 9, 40, true, &[(30, "Later."), (31, "Last.")]),
        passage("five six", 7, 50, true, &[(8, "Early."), (30, "Same day.")]),
        passage("nine ten", 5, 60, true, &[]),
    ];
    lib.update(id, Change::Passages(old.clone())).unwrap();
    pick(&mut reader, &mut lib, "three four five", Key::H);
    assert_eq!(
        lib.books[0].passages,
        [
            Passage {
                kept: 7,
                seen: 50,
                resting: true,
                ..passage(
                    "two three four five six",
                    0,
                    0,
                    true,
                    &[
                        (8, "Early."),
                        (30, "Later."),
                        (30, "Same day."),
                        (31, "Last.")
                    ]
                )
            },
            old[2].clone()
        ]
    );
    let mut woken = old.clone();
    woken[1].resting = false;
    lib.update(id, Change::Passages(woken)).unwrap();
    pick(&mut reader, &mut lib, "three four five", Key::H);
    assert!(!lib.books[0].passages[0].resting);
    lib.update(id, Change::Passages(old.clone())).unwrap();
    pick(&mut reader, &mut lib, "four", Key::H);
    let kept = lib.books[0].passages.clone();
    assert_eq!(kept.len(), 4);
    assert_eq!([&kept[0], &kept[2], &kept[3]], [&old[0], &old[1], &old[2]]);
    assert_eq!(kept[1], passage("four", today, 0, false, &[]));
    let version = lib.version;
    for (words, held) in [
        ("two three", 0),
        ("three", 0),
        ("wo thr", 0),
        ("four", 1),
        ("ine ten", 3),
        ("nine", 3),
    ] {
        pick(&mut reader, &mut lib, words, Key::H);
        assert_eq!(reader.think, None);
        pick(&mut reader, &mut lib, words, Key::N);
        assert_eq!(reader.think.take(), Some(kept[held].start), "{words}");
    }
    assert_eq!((lib.version, &lib.books[0].passages), (version, &kept));
    let start = base + line.find("nine").unwrap();
    for (length, fits) in [(5000, true), (5001, false)] {
        let long = Passage {
            stop: start + length,
            ..passage("ten", 3, 0, false, &[(4, "Kept.")])
        };
        lib.update(id, Change::Passages(vec![long.clone()]))
            .unwrap();
        let shown = pick(&mut reader, &mut lib, "ine ten", Key::H);
        let after = texts(&frame(&mut reader, &mut lib, vec![]));
        for (name, wanted) in [("Too long to keep", !fits), ("Keep", fits), ("Copy", true)] {
            assert_eq!(shown.iter().any(|t| t == name), wanted, "{name} {length}");
        }
        assert_eq!(after.iter().any(|t| t == "Too long to keep"), !fits);
        let now = &lib.books[0].passages;
        if fits {
            let ends = [now[0].start, now[0].stop];
            assert_eq!((now.len(), ends), (1, [start, start + length]));
            assert!(now[0].words.starts_with("nine ten\nParagraph 0 is a calm"));
            assert_eq!((now[0].kept, &now[0].thoughts), (3, &long.thoughts));
        } else {
            assert_eq!(now, &[long]);
        }
        frame(&mut reader, &mut lib, key(Key::Escape, Modifiers::NONE));
    }
    lib.update(id, Change::Passages(vec![])).unwrap();
    let version = lib.version;
    for name in [Key::H, Key::N] {
        frame(&mut reader, &mut lib, key(Key::A, Modifiers::CTRL));
        assert!(reader.bar.is_none());
        frame(&mut reader, &mut lib, key(name, Modifiers::NONE));
        let shown = texts(&frame(&mut reader, &mut lib, vec![]));
        assert!(shown.iter().any(|t| t == "Too long to keep"));
        assert!(reader.bar.is_some() && reader.think.is_none());
        frame(&mut reader, &mut lib, key(Key::Escape, Modifiers::NONE));
        assert!(reader.bar.is_none());
    }
    assert_eq!(lib.version, version);
}

#[test]
fn failed_keeps_leave_the_selection_for_another_try() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY.replace("First", "Quiet garden paths")).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    let away = meta.with_extension("away");
    let mut reader = Reader::open(&mut lib, id).unwrap();
    reader.dictionary.enabled = false;
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    app.launch = Entrance::DURATION;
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
    let mut window = eframe::Frame::_new_kittest();
    let time = std::cell::Cell::new(0.);
    let mut frame = |app: &mut App, events: Vec<Event>| {
        time.set(time.get() + 0.01);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.update(ctx, &mut window))
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let key = |key| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .to_vec()
    };
    let page = frame(&mut app, vec![]);
    std::thread::sleep(Duration::from_millis(520));
    let [from, to] = page
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with("Quiet garden paths") => {
                let row = &t.galley.rows[0];
                let left = t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.);
                Some([6, 18].map(|n| left + vec2(row.x_offset(n), 0.)))
            }
            _ => None,
        })
        .unwrap();
    for events in [
        vec![Event::PointerMoved(from)],
        vec![button(from, true)],
        vec![Event::PointerMoved(to)],
        vec![button(to, false)],
    ] {
        frame(&mut app, events);
    }
    fs::rename(&meta, &away).unwrap();
    for name in [Key::H, Key::N] {
        assert!(app.reader.as_ref().unwrap().bar.is_some());
        frame(&mut app, key(name));
        assert!(app.error.starts_with("Couldn’t keep this passage\n"));
        assert!(app.lib.as_ref().unwrap().books[0].passages.is_empty());
        frame(&mut app, vec![]);
        let reader = app.reader.as_ref().unwrap();
        assert!(reader.bar.is_none() && reader.think.is_none() && app.note.is_none());
        frame(&mut app, key(Key::Escape));
        assert!(app.error.is_empty() && app.reader.is_some());
        frame(&mut app, vec![]);
    }
    fs::rename(&away, &meta).unwrap();
    frame(&mut app, key(Key::H));
    assert!(app.error.is_empty());
    assert_eq!(
        app.lib.as_ref().unwrap().books[0].passages[0].words,
        "garden paths"
    );
    frame(&mut app, vec![]);
    assert!(app.reader.as_ref().unwrap().bar.is_none());
}

#[test]
fn escape_closes_the_selection_bar_before_the_book() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY.replace("First", "Quiet garden paths")).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    reader.dictionary.enabled = false;
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    app.launch = Entrance::DURATION;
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
    let mut window = eframe::Frame::_new_kittest();
    let time = std::cell::Cell::new(0.);
    let mut frame = |app: &mut App, events: Vec<Event>| {
        time.set(time.get() + 0.01);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.update(ctx, &mut window))
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let key = |key, modifiers| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
            .to_vec()
    };
    let page = frame(&mut app, vec![]);
    std::thread::sleep(Duration::from_millis(520));
    let [from, to] = page
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with("Quiet garden paths") => {
                let row = &t.galley.rows[0];
                let left = t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.);
                Some([6, 18].map(|n| left + vec2(row.x_offset(n), 0.)))
            }
            _ => None,
        })
        .unwrap();
    for events in [
        vec![Event::PointerMoved(from)],
        vec![button(from, true)],
        vec![Event::PointerMoved(to)],
        vec![button(to, false)],
        vec![],
    ] {
        frame(&mut app, events);
    }
    assert!(app.reader.as_ref().unwrap().bar.is_some());
    frame(&mut app, key(Key::Escape, Modifiers::NONE));
    let reader = app.reader.as_ref().unwrap();
    assert!(reader.bar.is_none());
    let copied = frame(&mut app, vec![Event::Copy]).platform_output.commands;
    assert!(copied.is_empty(), "{copied:?}");
    frame(&mut app, key(Key::H, Modifiers::NONE));
    assert!(app.lib.as_ref().unwrap().books[0].passages.is_empty());
    frame(&mut app, key(Key::Escape, Modifiers::NONE));
    assert!(app.reader.is_none());
}

#[test]
fn selection_bar_stays_clear_of_text_and_never_competes_with_the_dictionary() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..60)
        .map(|n| format!("<p>Row {n} garden river water light house time.</p>"))
        .collect::<String>();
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
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let width = std::cell::Cell::new(900.);
    let covered = std::cell::Cell::new(false);
    let time = std::cell::Cell::new(0.);
    let frame = |reader: &mut Reader, lib: &mut Library, active: bool, events: Vec<Event>| {
        time.set(time.get() + 0.01);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width.get(), 700.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let mut look = Appearance::default();
                reader
                    .show(ui, lib, &mut look, active, false, covered.get())
                    .unwrap();
            });
        })
    };
    let find = |out: &FullOutput, words: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) => {
                    let text = t.galley.text();
                    let start = text[..text.find(words)?].chars().count();
                    let row = &t.galley.rows[0];
                    let left = t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.);
                    let reach = vec2(0., row.size.y / 2.);
                    let [from, to] = [start, start + words.chars().count()]
                        .map(|n| left + vec2(row.x_offset(n), 0.));
                    Some(Rect::from_min_max(from - reach, to + reach))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{words}"))
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let key = |key, modifiers| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
            .to_vec()
    };
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0., -1.),
        modifiers: Modifiers::NONE,
    };
    let double = |reader: &mut Reader, lib: &mut Library, at: Pos2| {
        time.set(time.get() + 1.);
        frame(reader, lib, true, vec![Event::PointerMoved(at)]);
        for pressed in [true, false, true, false] {
            frame(reader, lib, true, vec![button(at, pressed)]);
        }
    };
    let page = frame(&mut reader, &mut lib, true, vec![]);
    let word = find(&page, "light");
    let last = (0..60)
        .rev()
        .find_map(|n| {
            let name = format!("Row {n} garden");
            page.shapes
                .iter()
                .any(|s| {
                    matches!(&s.shape, Shape::Text(t) if t.galley.text().starts_with(&name))
                        && s.shape.visual_bounding_rect().bottom() < 640.
                })
                .then_some(name)
        })
        .unwrap();
    let low = find(&page, &last);
    frame(
        &mut reader,
        &mut lib,
        true,
        vec![Event::PointerMoved(word.center())],
    );
    assert_eq!(reader.dictionary.word, "light");
    double(&mut reader, &mut lib, word.center());
    let bar = reader.bar.unwrap();
    assert_eq!(bar.height(), 40.);
    assert_eq!(bar.top(), (word.bottom() + 10.).round());
    assert!((bar.center().x - word.center().x).abs() < 1., "{bar:?}");
    assert!(reader.dictionary.word.is_empty());
    for step in [vec2(1., 0.), vec2(2., 3.)] {
        let moved = vec![Event::PointerMoved(word.center() + step)];
        frame(&mut reader, &mut lib, true, moved);
        assert!(reader.dictionary.word.is_empty() && reader.dictionary.deadline.is_none());
    }
    frame(&mut reader, &mut lib, true, vec![]);
    let idle = frame(&mut reader, &mut lib, true, vec![]);
    assert!(idle.viewport_output[&ViewportId::ROOT].repaint_delay > Duration::from_secs(60));
    let behind = (0..60)
        .map(|n| format!("Row {n} garden river water light house time."))
        .filter_map(|line| {
            let shape = page
                .shapes
                .iter()
                .find(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == line))?;
            let area = shape.shape.visual_bounding_rect();
            (area.top() > bar.top() - 20. && area.bottom() < bar.bottom() + 20.).then_some(area)
        })
        .next()
        .unwrap();
    let over = pos2(bar.left() + 2., behind.center().y);
    assert!(bar.contains(over));
    let icon = |out: FullOutput| out.platform_output.cursor_icon;
    assert_eq!(
        icon(frame(
            &mut reader,
            &mut lib,
            true,
            vec![Event::PointerMoved(over)]
        )),
        CursorIcon::Default
    );
    assert!(reader.dictionary.word.is_empty());
    frame(&mut reader, &mut lib, true, vec![button(over, true)]);
    assert!(reader.bar.is_some());
    frame(&mut reader, &mut lib, true, vec![button(over, false)]);
    assert!(reader.bar.is_some());
    let copied = frame(&mut reader, &mut lib, true, vec![Event::Copy]);
    assert!(
        matches!(&copied.platform_output.commands[..], [OutputCommand::CopyText(s)] if s == "light")
    );
    frame(&mut reader, &mut lib, true, vec![]);
    assert!(reader.bar.is_none());
    double(&mut reader, &mut lib, word.center());
    frame(&mut reader, &mut lib, false, vec![]);
    assert!(reader.bar.is_none());
    frame(&mut reader, &mut lib, true, vec![]);
    assert!(reader.bar.is_some());
    frame(&mut reader, &mut lib, true, key(Key::A, Modifiers::CTRL));
    assert!(reader.bar.is_none());
    double(&mut reader, &mut lib, word.center());
    for open in [true, false] {
        assert_eq!(reader.bar.is_some(), open);
        reader.panel = open;
        frame(&mut reader, &mut lib, true, vec![]);
        assert!(reader.bar.is_none());
    }
    double(&mut reader, &mut lib, word.center());
    for (size, shown) in [(860., true), (900., false)] {
        assert_eq!(reader.bar.is_some(), shown);
        width.set(size);
        frame(&mut reader, &mut lib, true, vec![]);
        assert!(reader.bar.is_none());
    }
    double(&mut reader, &mut lib, word.center());
    assert!(reader.bar.is_some());
    frame(
        &mut reader,
        &mut lib,
        true,
        key(Key::Escape, Modifiers::NONE),
    );
    assert!(reader.bar.is_none());
    frame(
        &mut reader,
        &mut lib,
        true,
        vec![Event::PointerMoved(word.center())],
    );
    assert_eq!(reader.dictionary.word, "light");
    double(&mut reader, &mut lib, word.center());
    covered.set(true);
    let toolbar = pos2(450., 20.);
    frame(
        &mut reader,
        &mut lib,
        true,
        vec![Event::PointerMoved(toolbar)],
    );
    assert!(reader.bar.is_some());
    for pressed in [true, false] {
        frame(&mut reader, &mut lib, true, vec![button(toolbar, pressed)]);
        assert!(reader.bar.is_none());
    }
    covered.set(false);
    let copied = frame(&mut reader, &mut lib, true, vec![Event::Copy]);
    assert_eq!(copied.platform_output.commands.len(), 1);
    double(&mut reader, &mut lib, word.center());
    let elsewhere = find(&page, "Row 4 garden").center();
    time.set(time.get() + 1.);
    frame(
        &mut reader,
        &mut lib,
        true,
        vec![Event::PointerMoved(elsewhere)],
    );
    for pressed in [true, false] {
        frame(
            &mut reader,
            &mut lib,
            true,
            vec![button(elsewhere, pressed)],
        );
        assert!(reader.bar.is_none() && reader.think.is_none());
    }
    assert!(
        frame(&mut reader, &mut lib, true, vec![Event::Copy])
            .platform_output
            .commands
            .is_empty()
    );
    double(&mut reader, &mut lib, low.center());
    let bar = reader.bar.unwrap();
    assert_eq!(bar.bottom(), (low.top() - 10.).round());
    time.set(time.get() + 1.);
    let first = find(&page, "Chapter").left_center();
    for events in [
        vec![Event::PointerMoved(first)],
        vec![button(first, true)],
        vec![Event::PointerMoved(low.right_center() + vec2(4., 0.))],
        vec![button(low.right_center() + vec2(4., 0.), false)],
    ] {
        frame(&mut reader, &mut lib, true, events);
    }
    let bar = reader.bar.unwrap();
    assert!(bar.top() >= 56. && bar.bottom() <= 700. - 8., "{bar:?}");
    frame(&mut reader, &mut lib, true, vec![wheel]);
    assert!(reader.bar.is_none());
    let mut resting = false;
    while !resting {
        std::thread::sleep(Duration::from_millis(5));
        let out = frame(&mut reader, &mut lib, true, vec![]);
        assert!(reader.bar.is_none());
        resting = out.viewport_output[&ViewportId::ROOT].repaint_delay > Duration::from_secs(1);
    }
    frame(&mut reader, &mut lib, true, key(Key::H, Modifiers::NONE));
    assert_eq!(lib.books[0].passages.len(), 1);
    assert!(
        lib.books[0].passages[0]
            .words
            .starts_with("Chapter One\nRow 0")
    );
}

#[test]
fn highlights_move_exactly_with_their_words() {
    use library::Passage;
    let paragraph = |n: usize| {
        format!(
            "Row {n} holds a quiet garden beside the river, and the long road home bends twice before the water, then it wraps onto a second line."
        )
    };
    let plain = (0..90).fold("Chapter One\n".to_owned(), |text, n| {
        text + &paragraph(n) + "\n"
    });
    for ratio in [1f32, 1.25, 1.5] {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        let body = (0..90)
            .map(|n| format!("<p>{}</p>", paragraph(n)))
            .collect::<String>();
        fs::write(
            &path,
            STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
        )
        .unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
        let list: Vec<_> = (0..90)
            .map(|n| {
                let from = plain.find(&paragraph(n)).unwrap();
                let at = |words: &str| {
                    let byte = from + paragraph(n).find(words).unwrap();
                    plain[..byte].chars().count()
                };
                Passage {
                    start: at("holds"),
                    stop: at(" line."),
                    words: String::new(),
                    thoughts: vec![],
                    kept: 1,
                    seen: 0,
                    resting: false,
                }
            })
            .collect();
        lib.update(id, Change::Passages(list)).unwrap();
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
        let mut drift = 0f32;
        let mut frame = |events: Vec<Event>| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
                focused: true,
                events,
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
                        .show(ui, &mut lib, &mut Appearance::default(), true, true, false)
                        .unwrap();
                });
                drift = 0.;
                if let Some((layer, first, last, shift)) = reader.drift.take() {
                    drift = -shift * ratio;
                    ctx.graphics(|g| {
                        let list = g.get(layer).unwrap();
                        let moved: Vec<_> = list.all_entries().take(last).skip(first).collect();
                        assert!(moved.iter().any(|s| matches!(s.shape, Shape::Text(_))));
                        assert!(!moved.iter().any(|s| matches!(s.shape, Shape::Mesh(_))));
                    });
                }
            });
            let mut marks: Vec<Vec<(Rect, f32)>> = vec![];
            let mut under = 0;
            for (n, s) in out.shapes.iter().enumerate() {
                if let Shape::Mesh(mesh) = &s.shape {
                    under = n;
                    for corner in mesh.vertices.chunks(4) {
                        let area = Rect::from_two_pos(corner[0].pos, corner[3].pos) * ratio;
                        for x in [area.left(), area.right(), area.top(), area.bottom()] {
                            assert!((x - x.round()).abs() < 0.01, "{area:?}");
                        }
                        let alpha = f32::from(corner[0].color.a());
                        match marks.last_mut() {
                            Some(strips)
                                if (strips.last().unwrap().0.bottom() - area.top()).abs() < 0.1
                                    && (strips[0].0.left() - area.left()).abs() < 0.1 =>
                            {
                                strips.push((area, alpha))
                            }
                            _ => marks.push(vec![(area, alpha)]),
                        }
                    }
                }
            }
            let mut rows = vec![];
            for (n, s) in out.shapes.iter().enumerate() {
                if let Shape::Text(t) = &s.shape
                    && t.galley.text().starts_with("Row ")
                {
                    assert!(n > under);
                    let text: Vec<char> = t.galley.text().chars().collect();
                    let find = |words: &str| {
                        let byte = t.galley.text().find(words).unwrap();
                        t.galley.text()[..byte].chars().count()
                    };
                    let [start, stop] = [find("holds"), find(" line.")];
                    let number = t.galley.text().split(' ').nth(1).unwrap().to_owned();
                    let mut index = 0;
                    for (k, row) in t.galley.rows.iter().enumerate() {
                        let end = index + row.glyphs.len();
                        let from = start.max(index);
                        let mut to = stop.min(end);
                        while to > from && text[to - 1] == ' ' {
                            to -= 1;
                        }
                        let y = (t.pos.y * ratio).round() - drift;
                        let area = Rect::from_min_max(
                            pos2(t.pos.x + row.pos.x + row.x_offset(from - index), 0.) * ratio,
                            pos2(t.pos.x + row.pos.x + row.x_offset(to - index), 0.) * ratio,
                        );
                        let top = y + row.pos.y * ratio;
                        rows.push((
                            (number.clone(), k),
                            area.x_range(),
                            [top, top + row.size.y * ratio],
                        ));
                        index = end;
                    }
                }
            }
            assert_eq!(marks.len(), rows.len());
            (marks, rows, drift)
        };
        let (marks, rows, drift) = frame(vec![]);
        assert!(drift == 0. && rows.len() > 8);
        let [tint, line] = [marks[0][0].1, marks[0].last().unwrap().1];
        assert_eq!([tint, line], [97., 191.]);
        for (strips, (_, x, [top, bottom])) in marks.iter().zip(&rows) {
            let tall = bottom - top;
            assert!((strips[0].0.left() - x.min).abs() <= 0.51, "{strips:?}");
            assert!((strips[0].0.right() - x.max).abs() <= 0.51, "{strips:?}");
            let inset = [
                strips[0].0.top() - top,
                bottom - strips.last().unwrap().0.bottom(),
            ];
            for gap in inset {
                assert!((0.06..0.12).contains(&(gap / tall)), "{ratio} {gap} {tall}");
            }
            let thick = strips.iter().filter(|s| s.1 == line).map(|s| s.0.height());
            assert_eq!(thick.sum::<f32>(), (1.25 * ratio).round());
        }
        let wheel = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., -3.),
            modifiers: Modifiers::NONE,
        };
        let mut offsets = HashMap::new();
        let mut drifts = vec![];
        let mut ghosts = 0;
        let mut turns = 0;
        let mut still = 0;
        let began = Instant::now();
        for n in 0.. {
            let enough = turns > 3 && drifts.len() > 60 && ghosts > 60;
            if enough && still > 2 {
                break;
            }
            assert!(began.elapsed() < Duration::from_secs(30));
            let turn = !enough && (still > 2 || n % 100 == 0);
            turns += u32::from(turn);
            let (marks, rows, drift) = frame(if turn { vec![wheel.clone()] } else { vec![] });
            if drift > 0. {
                drifts.push(drift);
                still = 0;
            } else {
                still += 1;
            }
            for (strips, (name, _, [top, bottom])) in marks.iter().zip(&rows) {
                let [first, last] = [strips[0], *strips.last().unwrap()];
                let full = strips.iter().find(|s| s.0.height() > 9.).unwrap().1;
                if full < tint {
                    ghosts += 1;
                    continue;
                }
                let edges = if drift > 0. {
                    let seam = strips
                        .iter()
                        .find(|s| {
                            s.0.height() < 1.1
                                && s.1 > tint - 0.5
                                && s.0.top() > first.0.top() + 1.5
                        })
                        .unwrap();
                    [
                        first.0.bottom() - first.1 / tint - top,
                        seam.0.bottom() - (seam.1 - tint) / (line - tint) - top,
                        last.0.top() + last.1 / line - bottom,
                    ]
                } else {
                    let seam = strips.iter().rfind(|s| s.1 == tint).unwrap();
                    [
                        first.0.top() - top,
                        seam.0.bottom() - top,
                        last.0.bottom() - bottom,
                    ]
                };
                let held = *offsets.entry(name.clone()).or_insert(edges);
                for (now, then) in edges.into_iter().zip(held) {
                    assert!(
                        (now - then).abs() < 0.03,
                        "{ratio} {drift} {name:?} {now} {then}"
                    );
                }
            }
        }
        for part in [0.0..0.3, 0.3..0.7, 0.7..1.0] {
            assert!(drifts.iter().any(|d| part.contains(d)));
        }
    }
}

#[test]
fn highlights_keep_every_page_readable() {
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(
        id,
        Change::Passages(vec![Passage {
            start: 12,
            stop: 24,
            words: "First & last".into(),
            thoughts: vec![(1, "Calm.".into())],
            kept: 1,
            seen: 0,
            resting: false,
        }]),
    )
    .unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let level = |rgb: [f32; 3]| {
        let [r, g, b] = rgb.map(|v| {
            let v = v / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let contrast = |a: [f32; 3], b: [f32; 3]| {
        let [a, b] = [level(a), level(b)];
        a.max(b) / a.min(b)
    };
    let mut pages: Vec<([u8; 3], [u8; 3])> = THEMES.iter().map(|t| (t.1, t.2)).collect();
    pages.extend([
        ([255; 3], [0; 3]),
        ([0; 3], [255; 3]),
        ([20, 20, 20], [140, 140, 140]),
        ([90, 90, 90], [226, 220, 208]),
        ([128, 128, 128], [16, 16, 16]),
        ([120, 110, 100], [160, 150, 140]),
        ([217, 151, 59], [38, 41, 43]),
        ([40, 60, 90], [170, 150, 120]),
        ([30, 30, 30], [170, 170, 170]),
        ([30, 30, 30], [150, 150, 150]),
        ([20, 20, 20], [160, 155, 150]),
    ]);
    let mut used = std::collections::HashSet::new();
    for (n, (paper, ink)) in pages.into_iter().enumerate() {
        let mut look = Appearance {
            paper,
            ink,
            ..Appearance::default()
        };
        let mut reader = Reader::open(&mut lib, id).unwrap();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            focused: true,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, &mut lib, &mut look, true, false, false)
                    .unwrap();
            });
        });
        let mesh = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .unwrap();
        let [paper, ink] = [paper, ink].map(|rgb| rgb.map(f32::from));
        let over = |c: Color32| {
            let left = 1. - f32::from(c.a()) / 255.;
            [
                f32::from(c.r()) + paper[0] * left,
                f32::from(c.g()) + paper[1] * left,
                f32::from(c.b()) + paper[2] * left,
            ]
        };
        let wash = mesh.vertices[0].color;
        let own = contrast(paper, ink);
        let floor = if own >= 4.5 { 4.5 } else { own * 0.9 };
        let reached = contrast(over(wash), ink);
        used.insert(wash.a());
        if n < 4 {
            assert!(reached >= 4.5, "{n} {reached}");
        }
        assert!(reached >= floor - 0.03 || wash.a() == 36, "{n} {reached}");
        for strong in [97u8, 77, 56] {
            if strong > wash.a() {
                let k = f32::from(strong) / 255.;
                let mixed = [217., 151., 59.]
                    .into_iter()
                    .zip(paper)
                    .map(|(gold, p)| gold * k + p * (1. - k))
                    .collect::<Vec<_>>();
                let missed = contrast([mixed[0], mixed[1], mixed[2]], ink);
                assert!(missed < floor + 0.03, "{n} {missed} {floor}");
            }
        }
        let line = mesh.vertices.last().unwrap().color;
        assert_eq!(line.a(), 191);
        let [brown, gold] = [[138., 90., 59.], [217., 151., 59.]];
        let best = contrast(paper, brown).max(contrast(paper, gold));
        let rule = [line.r(), line.g(), line.b()].map(|v| f32::from(v) * 255. / 191.);
        assert!((contrast(paper, rule) - best).abs() < 0.1, "{n} {rule:?}");
        let dot = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Circle(c) => Some(c),
                _ => None,
            })
            .unwrap();
        assert_eq!(dot.radius, 3.);
        let tone = [dot.fill.r(), dot.fill.g(), dot.fill.b()].map(f32::from);
        assert!((contrast(paper, tone) - best).abs() < 0.03);
    }
    assert!(used.len() > 2, "{used:?}");
}

#[test]
fn clicking_a_highlight_opens_its_note_but_selecting_does_not() {
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..60)
        .map(|n| format!("<p>Row {n} garden river water light house time.</p>"))
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let plain = (0..60).fold("Chapter One\n".to_owned(), |text, n| {
        text + &format!("Row {n} garden river water light house time.\n")
    });
    let at = |words: &str| plain.find(words).unwrap();
    let [first, second] = [
        [at("garden"), at("Row 1 garden") + "Row 1 garden".len()],
        [at("Row 4 garden") + 6, at("Row 4 garden") + 18],
    ];
    let list = [(first, vec![(1, "Calm.".to_owned())]), (second, vec![])]
        .map(|([start, stop], thoughts)| Passage {
            start,
            stop,
            words: "kept".into(),
            thoughts,
            kept: 1,
            seen: 0,
            resting: false,
        })
        .to_vec();
    lib.update(id, Change::Passages(list)).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    reader.dictionary.enabled = false;
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let frame = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        time.set(time.get() + 0.01);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        })
    };
    let find = |out: &FullOutput, words: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) => {
                    let text = t.galley.text();
                    let start = text[..text.find(words)?].chars().count();
                    let row = &t.galley.rows[0];
                    let left = t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.);
                    let reach = vec2(0., row.size.y / 2.);
                    let [from, to] = [start, start + words.chars().count()]
                        .map(|n| left + vec2(row.x_offset(n), 0.));
                    Some(Rect::from_min_max(from - reach, to + reach))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{words}"))
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let page = frame(&mut reader, &mut lib, vec![]);
    let dots: Vec<_> = page
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Circle(c) => Some(c.center),
            _ => None,
        })
        .collect();
    let column = find(&page, "Row 1 garden").left() - 38.4;
    let head = find(&page, "Row 0 garden");
    assert_eq!(dots.len(), 1);
    assert!((dots[0].x - column + 14.).abs() < 1.5, "{dots:?} {column}");
    assert!((dots[0].y - head.center().y).abs() < 1.);
    let words = find(&page, "Row 0 garden river").right_center() - vec2(12., 0.);
    let under = find(&page, "Row 1 garden").center();
    let other = find(&page, "Row 4 garden").right_center() - vec2(12., 0.);
    let plainly = find(&page, "Row 3 garden").center();
    for (spot, expected) in [
        (words, Some(first[0])),
        (under, Some(first[0])),
        (dots[0], Some(first[0])),
        (other, Some(second[0])),
        (plainly, None),
        (
            find(&page, "Row 0 garden").left_center() + vec2(4., 0.),
            None,
        ),
    ] {
        time.set(time.get() + 1.);
        let shown = frame(&mut reader, &mut lib, vec![Event::PointerMoved(spot)]);
        assert_eq!(
            shown.platform_output.cursor_icon == CursorIcon::PointingHand,
            expected.is_some()
        );
        frame(&mut reader, &mut lib, vec![button(spot, true)]);
        assert_eq!(reader.think, None);
        frame(&mut reader, &mut lib, vec![button(spot, false)]);
        assert_eq!(reader.think.take(), expected);
        assert!(reader.bar.is_none());
    }
    time.set(time.get() + 1.);
    frame(&mut reader, &mut lib, vec![Event::PointerMoved(words)]);
    for (step, held) in [(vec2(40., 0.), true), (vec2(80., 0.), true)] {
        if step.x < 60. {
            frame(&mut reader, &mut lib, vec![button(words, true)]);
        }
        let shown = frame(
            &mut reader,
            &mut lib,
            vec![Event::PointerMoved(words + step)],
        );
        assert_eq!(shown.platform_output.cursor_icon == CursorIcon::Text, held);
    }
    frame(
        &mut reader,
        &mut lib,
        vec![button(words + vec2(80., 0.), false)],
    );
    assert!(reader.think.is_none() && reader.bar.is_some());
    time.set(time.get() + 1.);
    for pressed in [true, false] {
        frame(&mut reader, &mut lib, vec![button(other, pressed)]);
        assert!(reader.think.is_none() && reader.bar.is_none());
    }
    time.set(time.get() + 1.);
    for pressed in [true, false] {
        frame(&mut reader, &mut lib, vec![button(other, pressed)]);
    }
    assert_eq!(reader.think.take(), Some(second[0]));
    for pressed in [true, false] {
        frame(&mut reader, &mut lib, vec![button(other, pressed)]);
    }
    assert!(reader.think.is_none() && reader.bar.is_some());
    let copied = frame(&mut reader, &mut lib, vec![Event::Copy]);
    assert!(
        matches!(&copied.platform_output.commands[..], [OutputCommand::CopyText(s)] if s == "garden")
    );
    time.set(time.get() + 1.);
    frame(&mut reader, &mut lib, vec![button(words, true)]);
    frame(
        &mut reader,
        &mut lib,
        vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., -1.),
            modifiers: Modifiers::NONE,
        }],
    );
    frame(&mut reader, &mut lib, vec![button(words, false)]);
    reader.think = None;
    let began = Instant::now();
    loop {
        let views = frame(&mut reader, &mut lib, vec![]).viewport_output;
        if views[&ViewportId::ROOT].repaint_delay > Duration::from_secs(1) {
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(30));
    }
    assert_eq!(reader.spot, None);
    let page = frame(&mut reader, &mut lib, vec![]);
    let other = find(&page, "Row 4 garden").right_center() - vec2(12., 0.);
    for (lines, expected) in [(0., Some(second[0])), (1., None)] {
        time.set(time.get() + 1.);
        frame(
            &mut reader,
            &mut lib,
            vec![
                Event::PointerMoved(other),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0., -lines),
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        for pressed in [true, false] {
            frame(&mut reader, &mut lib, vec![button(other, pressed)]);
        }
        assert_eq!(reader.think.take(), expected);
    }
    let page = frame(&mut reader, &mut lib, vec![]);
    for (start, ends) in [
        (
            first[0],
            ["Row 0 garden river water light house time.", "Row 1 garden"],
        ),
        (second[0], ["Row 4 garden river", "Row 4 garden river"]),
    ] {
        reader.noted = Some(start);
        frame(&mut reader, &mut lib, vec![]);
        let spot = reader.spot.unwrap();
        let [top, bottom] = ends.map(|words| find(&page, words));
        assert!((spot.top() - top.top()).abs() < 1.);
        assert!((spot.bottom() - bottom.bottom()).abs() < 1.);
        assert!((spot.right() - top.right()).abs() < 1.);
    }
    reader.noted = Some(5000);
    frame(&mut reader, &mut lib, vec![]);
    assert_eq!(reader.spot, None);
}

#[test]
fn highlight_changes_blend_only_where_something_changed() {
    use library::Passage;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(
        &path,
        STORY.replace(
            "<p>First &amp; <emphasis>last</emphasis>.</p>",
            "<p>alpha bravo charlie delta echo foxtrot golf hotel</p>",
        ),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let line = "alpha bravo charlie delta echo foxtrot golf hotel";
    let passage = |words: &str| Passage {
        start: 12 + line.find(words).unwrap(),
        stop: 12 + line.find(words).unwrap() + words.len(),
        words: words.into(),
        thoughts: vec![],
        kept: 1,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage("alpha bravo")]))
        .unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let frame = |reader: &mut Reader, lib: &mut Library, animate: bool| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            focused: true,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, animate, false)
                    .unwrap();
            });
        });
        let (row, left) = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == line => {
                    let row = t.galley.rows[0].clone();
                    let left = t.pos.x + row.pos.x;
                    Some((row, left))
                }
                _ => None,
            })
            .unwrap();
        let levels = line
            .split(' ')
            .map(|word| {
                let start = line.find(word).unwrap();
                let x = left + (row.x_offset(start) + row.x_offset(start + word.len())) / 2.;
                out.shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Mesh(mesh) => Some(mesh),
                        _ => None,
                    })
                    .flat_map(|mesh| mesh.vertices.chunks(4))
                    .filter(|c| c[0].pos.x < x && x < c[3].pos.x && c[3].pos.y - c[0].pos.y > 9.)
                    .map(|c| i32::from(c[0].color.a()))
                    .sum::<i32>()
            })
            .collect::<Vec<_>>();
        let busy = out.viewport_output[&ViewportId::ROOT].repaint_delay < Duration::from_secs(1);
        (levels, busy)
    };
    let full = 97;
    let still = |held: [i32; 8]| (held.map(|n| n * full).to_vec(), false);
    assert_eq!(
        frame(&mut reader, &mut lib, true).0,
        still([1, 1, 0, 0, 0, 0, 0, 0]).0
    );
    frame(&mut reader, &mut lib, true);
    assert_eq!(
        frame(&mut reader, &mut lib, true),
        still([1, 1, 0, 0, 0, 0, 0, 0])
    );
    lib.update(
        id,
        Change::Passages(vec![passage("alpha bravo charlie delta")]),
    )
    .unwrap();
    let mut last = vec![full, full, 0, 0, 0, 0, 0, 0];
    let mut steps = vec![];
    let began = Instant::now();
    let first = began;
    let mut lit = None;
    while began.elapsed() < Duration::from_millis(100) {
        let shown = lit.map(|at: Instant| at.elapsed());
        let (now, busy) = frame(&mut reader, &mut lib, true);
        let early = began.elapsed() < Duration::from_millis(150);
        lit.get_or_insert_with(Instant::now);
        assert!(busy || !early);
        assert!(steps.is_empty() || !early || (1..full).contains(&now[2]));
        let late = shown.is_some_and(|age| age > Duration::from_millis(60));
        assert!(!late || now[2] > full / 2, "{shown:?} {now:?}");
        assert_eq!([&now[..2], &now[4..]].concat(), [full, full, 0, 0, 0, 0]);
        assert!(now[2] == now[3] && now[2] >= last[2]);
        steps.push(now[2]);
        last = now;
        std::thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(steps[0], 0);
    lib.update(
        id,
        Change::Passages(vec![
            passage("alpha"),
            passage("charlie delta echo foxtrot"),
        ]),
    )
    .unwrap();
    let mut spread = 0;
    loop {
        let (now, busy) = frame(&mut reader, &mut lib, true);
        assert_eq!(now[0], full);
        assert!(now[1] <= last[1] && now[2] >= last[2] && now[4] >= last[4]);
        assert!(now[2] == now[3] && now[4] == now[5] && now[6..] == [0, 0]);
        assert!(now[2] < full || first.elapsed() > Duration::from_millis(150));
        spread = spread.max(now[2] - now[4]);
        last = now;
        if !busy {
            break;
        }
        assert!(first.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(3));
    }
    assert!(spread > 0);
    frame(&mut reader, &mut lib, true);
    assert_eq!(
        frame(&mut reader, &mut lib, true),
        still([1, 0, 1, 1, 1, 1, 0, 0])
    );
    lib.update(id, Change::Passages(vec![passage("golf")]))
        .unwrap();
    assert_eq!(
        frame(&mut reader, &mut lib, false).0,
        still([0, 0, 0, 0, 0, 0, 1, 0]).0
    );
    frame(&mut reader, &mut lib, false);
    assert_eq!(
        frame(&mut reader, &mut lib, false),
        still([0, 0, 0, 0, 0, 0, 1, 0])
    );
}

#[test]
fn jumps_show_the_passage_at_every_size() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let paragraph = |n: usize| {
        format!(
            "Row {n} holds a quiet garden beside the river, and the long road home bends twice before the water, then it wraps onto a second line with the word harbour{n} near its end."
        )
    };
    let oak = ["Oak"; 60].join(" ");
    let body = (0..200)
        .map(|n| match n {
            120 => format!(
                "<table><tr><td>{}</td><td>{oak}</td></tr><tr><td>Birch</td><td>Quick</td></tr></table>",
                paragraph(n)
            ),
            _ => format!("<p>{}</p>", paragraph(n)),
        })
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(id, Change::Position(4000, 3., 0.2)).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let plain = (0..200).fold("Chapter One\n".to_owned(), |text, n| {
        if n == 120 {
            text + &format!("{}\n{oak}\nBirch\nQuick\n", paragraph(n))
        } else {
            text + &paragraph(n) + "\n"
        }
    });
    for (size, ratio, zoom) in [
        (vec2(900., 700.), 1f32, 100),
        (vec2(1180., 800.), 1.25, 75),
        (vec2(2048., 1090.), 1.5, 130),
        (vec2(520., 480.), 1., 200),
        (vec2(640., 900.), 1.25, 150),
    ] {
        let mut look = Appearance {
            zoom,
            ..Appearance::default()
        };
        for n in [0, 1, 7, 88, 120, 160, 198, 199] {
            let word = format!("harbour{n} ");
            let start = plain[..plain.find(&word).unwrap()].chars().count();
            let mut reader = Reader::new(&lib, id, Some(start)).unwrap();
            let mut seen = vec![];
            for _ in 0..2 {
                let mut input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    focused: true,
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
                            .show(ui, &mut lib, &mut look, true, false, false)
                            .unwrap();
                    });
                });
                let place = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) => {
                            let at = t.galley.text().find(&word)?;
                            let mut index = 0;
                            t.galley.rows.iter().find_map(|row| {
                                index += row.glyphs.len() + usize::from(row.ends_with_newline);
                                let top = t.pos.y + row.pos.y;
                                (at < index).then_some([top, top + row.size.y])
                            })
                        }
                        _ => None,
                    })
                    .unwrap();
                let head = out.shapes.iter().find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == "Chapter One" => Some(t.pos.y),
                    _ => None,
                });
                seen.push((place, head));
            }
            assert_eq!(seen[0], seen[1]);
            let ([top, bottom], head) = seen[0];
            assert!(n > 0 || zoom > 100 || head > Some(40.), "{size} {head:?}");
            let head = head > Some(0.);
            assert!(top >= 0. && bottom <= size.y, "{size} {zoom} {n} {top}");
            let off = top - size.y * 0.3;
            let line = 38.4 * zoom as f32 / 100.;
            let slack = if head { 70. } else { line + 6. };
            assert!(n > 197 || off < slack, "{size} {zoom} {n} {off}");
            assert!(head || off > -40., "{size} {zoom} {n} {off}");
        }
    }
    let kept = lib.db.query_row(
        "SELECT anchor,shift,progress FROM books WHERE id=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    );
    assert_eq!(kept.unwrap(), (4000, 3., 0.2));
}

#[test]
fn visits_leave_the_saved_place_and_the_shelf_alone() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let mut ids = vec![];
    for title in ["Older Book", "Newer Book"] {
        let path = home.path().join(format!("{title}.fb2"));
        let body = (0..260)
            .map(|n| format!("<p>Row {n} of the {title} by the river.</p>"))
            .collect::<String>();
        fs::write(
            &path,
            STORY
                .replace("Quiet Garden", title)
                .replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
        )
        .unwrap();
        let id = lib.import(&path).unwrap();
        lib.update(id, Change::Open).unwrap();
        lib.update(id, Change::Position(7000, -4.5, 0.75)).unwrap();
        ids.push(id);
    }
    let metas: Vec<_> = lib
        .books
        .iter()
        .map(|b| b.dir.join("metadata.db"))
        .collect();
    let order: Vec<_> = lib.books.iter().map(|b| b.id).collect();
    assert_eq!(order, [ids[1], ids[0]]);
    let rows = |lib: &Library| {
        let query = "SELECT title,anchor,shift,progress,opened FROM books ORDER BY title DESC";
        let read = |db: &Connection| {
            db.prepare(query)
                .unwrap()
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, f64>(2)?,
                        r.get::<_, Option<f64>>(3)?,
                        r.get::<_, f64>(4)?,
                    ))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect::<Vec<_>>()
        };
        let mut all = read(&lib.db);
        for meta in &metas {
            all.extend(read(&Connection::open(meta).unwrap()));
        }
        all
    };
    let before = rows(&lib);
    assert_eq!(before.len(), 4);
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
    let mut window = eframe::Frame::_new_kittest();
    let mut frame = |app: &mut App, width: f32, close: bool, events: Vec<Event>| {
        std::thread::sleep(Duration::from_millis(4));
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        if close {
            let root = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
            root.events.push(ViewportEvent::Close);
        }
        let out = ctx.run(input, |ctx| app.update(ctx, &mut window));
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos.y)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let wheel = |lines: f32, modifiers| Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0., -lines),
        modifiers,
    };
    let key = |key| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .to_vec()
    };
    for close in [false, true] {
        let lib = app.lib.as_ref().unwrap();
        app.reader = Some(Reader::new(lib, ids[0], Some(1200)).unwrap());
        for _ in 0..60 {
            frame(&mut app, 1180., false, vec![]);
        }
        for (width, events) in [
            (1180., vec![wheel(1., Modifiers::NONE)]),
            (1180., vec![wheel(1., Modifiers::NONE)]),
            (1180., vec![wheel(1., Modifiers::CTRL)]),
            (900., vec![]),
            (900., key(Key::ArrowUp)),
            (900., vec![wheel(-1., Modifiers::CTRL)]),
            (1180., key(Key::PageDown)),
        ]
        .into_iter()
        .skip(if close { 5 } else { 0 })
        {
            frame(&mut app, width, false, events);
            for _ in 0..90 {
                frame(&mut app, width, false, vec![]);
            }
            assert_eq!(rows(app.lib.as_ref().unwrap()), before);
        }
        let shown = frame(&mut app, 1180., false, vec![]);
        assert!(shown.iter().any(|t| t.0 == "Back to 75%"));
        if close {
            frame(&mut app, 1180., true, vec![]);
            app.on_exit(None);
        } else {
            frame(&mut app, 1180., false, key(Key::Escape));
            assert!(app.reader.is_none() && app.error.is_empty());
        }
        let lib = app.lib.as_ref().unwrap();
        assert_eq!(rows(lib), before, "close {close}");
        let now: Vec<_> = lib.books.iter().map(|b| (b.id, b.progress)).collect();
        assert_eq!(now, [(ids[1], Some(0.75)), (ids[0], Some(0.75))]);
    }
}

#[test]
fn returning_from_a_visit_restores_the_exact_place() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..500)
        .map(|n| format!("<p>Row {n} holds a quiet garden by the river.</p>"))
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let plain = (0..500).fold("Chapter One\n".to_owned(), |text, n| {
        text + &format!("Row {n} holds a quiet garden by the river.\n")
    });
    let at = |n: usize| plain.find(&format!("Row {n} ")).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let width = std::cell::Cell::new(900.);
    let failures = std::cell::Cell::new(0);
    let frame = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width.get(), 700.))),
            focused: true,
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let shown = reader.show(ui, lib, &mut Appearance::default(), true, true, false);
                failures.set(failures.get() + usize::from(shown.is_err()));
            });
        });
        let texts = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
                _ => None,
            })
            .collect::<Vec<_>>();
        let delay = out.viewport_output[&ViewportId::ROOT].repaint_delay;
        (texts, delay)
    };
    let settle = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        frame(reader, lib, events);
        let began = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(3));
            let (texts, delay) = frame(reader, lib, vec![]);
            if delay > Duration::from_secs(1) && began.elapsed() > Duration::from_millis(60) {
                return texts;
            }
            assert!(began.elapsed() < Duration::from_secs(30));
        }
    };
    let key = |key| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .to_vec()
    };
    let wheel = |lines: f32| {
        vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., -lines),
            modifiers: Modifiers::NONE,
        }]
    };
    let press = |pos: Pos2| {
        [true, false].map(|pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        })
    };
    let rows = |texts: &[(String, Rect)]| {
        texts
            .iter()
            .filter(|t| t.0.starts_with("Row "))
            .map(|t| (t.0.clone(), t.1.top()))
            .collect::<Vec<_>>()
    };
    let pill = |texts: &[(String, Rect)]| {
        texts
            .iter()
            .find(|t| t.0.starts_with("Back to "))
            .map(|t| (t.0.clone(), t.1.center()))
    };
    let saved = |lib: &Library| {
        let read = |db: &Connection| {
            db.query_row("SELECT anchor,shift,progress,opened FROM books", [], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, f64>(2)?,
                    r.get::<_, f64>(3)?,
                ))
            })
            .unwrap()
        };
        let kept = read(&lib.db);
        assert_eq!(kept, read(&Connection::open(&meta).unwrap()));
        kept
    };
    lib.update(id, Change::Position(at(300), 7., 0.6)).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    settle(&mut reader, &mut lib, vec![]);
    let place = settle(&mut reader, &mut lib, wheel(2.));
    let old = saved(&lib);
    assert!(old.0 > at(300) as i64 && pill(&place).is_none());
    let label = format!("Back to {:.0}%", (old.2 * 100.).round());
    let mut reader = Reader::new(&lib, id, Some(at(80))).unwrap();
    let landed = settle(&mut reader, &mut lib, vec![]);
    assert!(rows(&landed).iter().any(|r| r.0.starts_with("Row 80 ")));
    assert_eq!(pill(&landed).unwrap().0, label);
    for (step, adopted) in [(3, false), (1, true)] {
        for _ in 1..step {
            frame(&mut reader, &mut lib, key(Key::PageDown));
        }
        settle(&mut reader, &mut lib, key(Key::PageDown));
        let now = saved(&lib);
        assert_eq!(now != old, adopted);
        assert_eq!((now.3 > old.3, now.0 < old.0), (adopted, adopted));
    }
    let opened = saved(&lib).3;
    let away = settle(&mut reader, &mut lib, wheel(1.));
    assert_eq!(saved(&lib).3, opened);
    let (name, middle) = pill(&away).unwrap();
    assert_eq!(name, label);
    frame(&mut reader, &mut lib, vec![Event::PointerMoved(middle)]);
    let returned = settle(&mut reader, &mut lib, press(middle).to_vec());
    assert_eq!(rows(&returned), rows(&place));
    assert!(pill(&returned).is_none());
    let now = saved(&lib);
    assert_eq!((now.0, now.1, now.2, now.3), (old.0, old.1, old.2, opened));
    assert!(reader.think.is_none() && reader.bar.is_none());
    let shown = settle(&mut reader, &mut lib, key(Key::PageDown));
    assert!(saved(&lib).0 > old.0 && pill(&shown).is_none());
    let place = rows(&shown);
    let old = saved(&lib);
    let mut reader = Reader::new(&lib, id, Some(at(400))).unwrap();
    let landed = settle(&mut reader, &mut lib, wheel(1.));
    assert_eq!(saved(&lib), old);
    let top = rows(&landed)[1].0.clone();
    for size in [1300., 700., 900.] {
        width.set(size);
        let shown = settle(&mut reader, &mut lib, vec![]);
        assert!(rows(&shown)[..3].iter().any(|r| r.0 == top), "{size}");
        assert_eq!(saved(&lib), old);
    }
    assert_eq!(rows(&settle(&mut reader, &mut lib, vec![])), rows(&landed));
    let shown = settle(&mut reader, &mut lib, vec![]);
    let middle = pill(&shown).unwrap().1;
    frame(&mut reader, &mut lib, vec![Event::PointerMoved(middle)]);
    for _ in 0..20 {
        frame(&mut reader, &mut lib, press(middle).to_vec());
        reader.shut.as_mut().unwrap().1 = Instant::now() + Duration::from_secs(60);
        std::thread::sleep(Duration::from_millis(20));
    }
    let nearly = rows(&frame(&mut reader, &mut lib, vec![]).0);
    assert!(nearly.iter().any(|r| place.iter().any(|p| p.0 == r.0)));
    assert_eq!(rows(&settle(&mut reader, &mut lib, vec![])), place);
    let now = saved(&lib);
    assert_eq!((now.0, now.1, now.2), (old.0, old.1, old.2));
    assert!(now.3 > old.3);
}

#[test]
fn reading_on_from_a_visit_saves_again_at_the_right_moment() {
    let scene = |part: usize| {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        let body = (0..500)
            .map(|n| format!("<p>Row {n} holds a quiet garden by the river.</p>"))
            .collect::<String>();
        fs::write(
            &path,
            STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
        )
        .unwrap();
        let plain = (0..500).fold("Chapter One\n".to_owned(), |text, n| {
            text + &format!("Row {n} holds a quiet garden by the river.\n")
        });
        let at = |n: usize| plain.find(&format!("Row {n} ")).unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
        let meta = lib.books[0].dir.join("metadata.db");
        let ctx = Context::default();
        let mut fonts = FontDefinitions::default();
        for name in [
            "Regular",
            "Italic",
            "Bold",
            "BoldItalic",
            "SemiBold",
            "Medium",
        ] {
            fonts.families.insert(
                FontFamily::Name(name.into()),
                fonts.families[&FontFamily::Proportional].clone(),
            );
        }
        ctx.set_fonts(fonts);
        let width = std::cell::Cell::new(900.);
        let failures = std::cell::Cell::new(0);
        let frame = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width.get(), 700.))),
                focused: true,
                events,
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let shown = reader.show(ui, lib, &mut Appearance::default(), true, true, false);
                    failures.set(failures.get() + usize::from(shown.is_err()));
                });
            });
            let texts = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
                    _ => None,
                })
                .collect::<Vec<_>>();
            let delay = out.viewport_output[&ViewportId::ROOT].repaint_delay;
            (texts, delay)
        };
        let settle = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
            frame(reader, lib, events);
            let began = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(3));
                let (texts, delay) = frame(reader, lib, vec![]);
                if delay > Duration::from_secs(1) && began.elapsed() > Duration::from_millis(60) {
                    return texts;
                }
                assert!(began.elapsed() < Duration::from_secs(30));
            }
        };
        let key = |key| {
            [true, false]
                .map(|pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .to_vec()
        };
        let wheel = |lines: f32| {
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0., -lines),
                modifiers: Modifiers::NONE,
            }]
        };
        let rows = |texts: &[(String, Rect)]| {
            texts
                .iter()
                .filter(|t| t.0.starts_with("Row "))
                .map(|t| (t.0.clone(), t.1.top()))
                .collect::<Vec<_>>()
        };
        let pill = |texts: &[(String, Rect)]| {
            texts
                .iter()
                .find(|t| t.0.starts_with("Back to "))
                .map(|t| (t.0.clone(), t.1.center()))
        };
        let saved = |lib: &Library| {
            let read = |db: &Connection| {
                db.query_row("SELECT anchor,shift,progress,opened FROM books", [], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, f64>(1)?,
                        r.get::<_, f64>(2)?,
                        r.get::<_, f64>(3)?,
                    ))
                })
                .unwrap()
            };
            let kept = read(&lib.db);
            assert_eq!(kept, read(&Connection::open(&meta).unwrap()));
            kept
        };
        if part == 0 {
            lib.update(id, Change::Position(at(300), 7., 0.6)).unwrap();
            let mut reader = Reader::open(&mut lib, id).unwrap();
            settle(&mut reader, &mut lib, wheel(1.));
            let old = saved(&lib);
            let head = plain[..old.0 as usize].rfind("Row ").unwrap();
            let number: usize = plain[head + 4..]
                .split(' ')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let mut reader = Reader::new(&lib, id, Some(at(number - 6))).unwrap();
            let mut shown = settle(&mut reader, &mut lib, vec![]);
            assert!(
                rows(&shown)
                    .iter()
                    .any(|r| r.0.starts_with(&format!("Row {number} ")))
            );
            let mut passed = false;
            let mut waited = false;
            while !passed {
                shown = settle(&mut reader, &mut lib, wheel(2.));
                let first = rows(&shown)
                    .iter()
                    .find(|r| r.1 >= 0.)
                    .map(|r| r.0.split(' ').nth(1).unwrap().parse::<usize>().unwrap())
                    .unwrap();
                if first < number + 5 {
                    waited |= first > number;
                    assert_eq!(saved(&lib), old);
                } else if first > number + 7 {
                    passed = true;
                    assert!(saved(&lib).0 > old.0 && saved(&lib).3 > old.3);
                    assert!(pill(&shown).is_none());
                }
            }
            assert!(waited);
        } else if part == 1 {
            for (ahead, held) in [(28, true), (8, false)] {
                lib.update(id, Change::Position(at(100), -5., 0.2)).unwrap();
                let old = saved(&lib);
                let mut reader = Reader::new(&lib, id, Some(at(100 + ahead))).unwrap();
                let landed = settle(&mut reader, &mut lib, vec![]);
                assert_eq!(pill(&landed).is_some(), held);
                let shown = settle(&mut reader, &mut lib, key(Key::PageDown));
                assert_eq!((saved(&lib) == old, pill(&shown).is_some()), (held, held));
            }
            lib.update(id, Change::Position(0, -72., 0.)).unwrap();
            let old = saved(&lib);
            let mut reader = Reader::new(&lib, id, Some(at(300))).unwrap();
            let landed = settle(&mut reader, &mut lib, vec![]);
            assert_eq!(pill(&landed).unwrap().0, "Back to 0%");
            let shown = settle(&mut reader, &mut lib, key(Key::Home));
            assert!(saved(&lib).3 > old.3 && pill(&shown).is_none());
            let shown = settle(&mut reader, &mut lib, key(Key::End));
            assert!(saved(&lib).2 > 0.99 && pill(&shown).is_none());
        } else {
            lib.update(id, Change::Position(at(20), -5., 0.1)).unwrap();
            let old = saved(&lib);
            let mut reader = Reader::new(&lib, id, Some(at(300))).unwrap();
            settle(&mut reader, &mut lib, vec![]);
            let hidden = meta.with_extension("away");
            fs::rename(&meta, &hidden).unwrap();
            assert_eq!(failures.get(), 0);
            for _ in 0..5 {
                frame(&mut reader, &mut lib, key(Key::PageDown));
            }
            let began = Instant::now();
            while failures.get() == 0 {
                assert!(began.elapsed() < Duration::from_secs(30));
                std::thread::sleep(Duration::from_millis(5));
                frame(&mut reader, &mut lib, vec![]);
            }
            let began = Instant::now();
            while began.elapsed() < Duration::from_millis(500) {
                std::thread::sleep(Duration::from_millis(5));
                frame(&mut reader, &mut lib, vec![]);
            }
            assert_eq!(failures.get(), 1);
            fs::rename(&hidden, &meta).unwrap();
            assert_eq!(saved(&lib), old);
        }
    };
    std::thread::scope(|threads| {
        for part in 0..3 {
            threads.spawn(move || scene(part));
        }
    });
}

#[test]
fn return_pill_never_touches_the_text() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..200)
        .map(|n| {
            format!(
                "<p>Row {n} holds a quiet garden beside the river and wraps in a narrow column.</p>"
            )
        })
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(id, Change::Position(14_000, -5., 1.)).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic", "Medium"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    fonts.font_data.insert(
        "Inter".into(),
        FontData::from_static(include_bytes!(concat!(env!("OUT_DIR"), "/Inter-600.ttf"))).into(),
    );
    fonts
        .families
        .insert(FontFamily::Name("SemiBold".into()), vec!["Inter".into()]);
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let mut kinds = [0; 2];
    for ratio in [1f32, 1.25, 1.5, 1.75] {
        for width in [520f32, 760., 1040., 1180., 1300., 1600., 2560.] {
            for margin in [-1, 2, 5, 8, 9, 10, 12, 20, 35] {
                let mut look = Appearance {
                    margins: [margin, margin],
                    ..Appearance::default()
                };
                let mut reader = Reader::new(&lib, id, Some(3000)).unwrap();
                reader.dictionary.enabled = false;
                let mut frame = |reader: &mut Reader, events: Vec<Event>| {
                    time.set(time.get() + 0.3);
                    let mut input = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 700.))),
                        time: Some(time.get()),
                        focused: true,
                        events,
                        ..Default::default()
                    };
                    input
                        .viewports
                        .get_mut(&ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(ratio);
                    ctx.run(input, |ctx| {
                        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            reader
                                .show(ui, &mut lib, &mut look, true, false, false)
                                .unwrap();
                        });
                    })
                };
                frame(&mut reader, vec![]);
                let out = frame(&mut reader, vec![]);
                let case = format!("{ratio} {width} {margin}");
                let mut column = f32::MAX;
                let mut percent = Rect::NOTHING;
                let mut words = Rect::NOTHING;
                let mut place = Rect::NOTHING;
                let mut points = 0.;
                for s in &out.shapes {
                    match &s.shape {
                        Shape::Text(t) if t.galley.text().starts_with("Row ") => {
                            column = column.min(t.pos.x);
                        }
                        Shape::Text(t) if t.galley.text() == "Back to 100%" => {
                            words = Rect::from_min_size(t.pos, t.galley.size());
                            points = t.galley.job.sections[0].format.font_id.size;
                        }
                        Shape::Text(t) if t.galley.text().ends_with('%') => {
                            percent = Rect::from_min_size(t.pos, t.galley.size());
                        }
                        Shape::Rect(r) if r.corner_radius.nw == 10 => place = r.rect,
                        _ => {}
                    }
                }
                assert!(place.contains_rect(words.shrink(1.)), "{case} {place:?}");
                assert!(points != 14. || words.width() <= column - 19.5, "{case}");
                let full = words.width() * 17. / points + 10.;
                assert!(points == 17. || full > column - 20., "{case} {points}");
                assert!(place.left() >= 0. && place.right() <= width, "{case}");
                assert!(
                    place.bottom() <= 700. && !place.intersects(percent),
                    "{case}"
                );
                if place.bottom() < percent.top() + 1. {
                    kinds[0] += 1;
                    assert!(place.right() <= column - 5., "{case} {place:?} {column}");
                } else {
                    kinds[1] += 1;
                    assert!(
                        place.top() >= 644. && place.left() > percent.right(),
                        "{case}"
                    );
                }
                assert!(
                    out.viewport_output[&ViewportId::ROOT].repaint_delay > Duration::from_secs(60)
                );
                frame(&mut reader, vec![Event::PointerMoved(place.center())]);
                for events in [
                    vec![Event::PointerButton {
                        pos: place.center(),
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    }],
                    vec![Event::PointerMoved(pos2(width / 2., 300.))],
                    vec![Event::PointerButton {
                        pos: pos2(width / 2., 300.),
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    }],
                ] {
                    frame(&mut reader, events);
                }
                let copied = frame(&mut reader, vec![Event::Copy]);
                assert!(copied.platform_output.commands.is_empty(), "{case}");
                assert!(reader.bar.is_none());
            }
        }
    }
    assert!(kinds[0] > 40 && kinds[1] > 40, "{kinds:?}");
}

#[test]
fn quick_second_clicks_on_the_bar_do_not_reach_the_page() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..60)
        .map(|n| format!("<p>Row {n} garden river water light house time every garden river.</p>"))
        .collect::<String>();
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
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let mut frame = |reader: &mut Reader, events: Vec<Event>| {
        time.set(time.get() + 0.02);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            time: Some(time.get()),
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
    let button = |pos, pressed| {
        vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]
    };
    let page = frame(&mut reader, vec![]);
    for (n, name) in [(1, "Keep"), (4, "Add Thought"), (7, "Copy")] {
        let line = format!("Row {n} ");
        let word = page
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with(&line) => {
                    let row = &t.galley.rows[0];
                    let left = t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.);
                    Some(left + vec2(row.x_offset(33), 0.))
                }
                _ => None,
            })
            .unwrap();
        time.set(time.get() + 1.);
        frame(&mut reader, vec![Event::PointerMoved(word)]);
        for pressed in [true, false, true, false] {
            frame(&mut reader, button(word, pressed));
        }
        let shown = frame(&mut reader, vec![]);
        assert!(reader.bar.is_some());
        let at = shown
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == name => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap();
        time.set(time.get() + 1.);
        frame(&mut reader, vec![Event::PointerMoved(at)]);
        let lock = (name != "Copy").then(|| {
            let other = Connection::open(root.path().join("library.db")).unwrap();
            other.execute_batch("BEGIN EXCLUSIVE").unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                let freed = Instant::now();
                drop(other);
                freed
            })
        });
        let mut copied = 0;
        for pressed in [true, false] {
            let out = frame(&mut reader, button(at, pressed));
            copied += out.platform_output.commands.len();
        }
        let freed = lock.map(|lock| lock.join().unwrap());
        let (area, closed) = reader.shut.unwrap();
        assert!(area.contains(at), "{name}");
        assert!(freed.is_none_or(|freed| closed >= freed), "{name}");
        reader.shut = Some((area, Instant::now() + Duration::from_secs(60)));
        for pressed in [true, false] {
            let out = frame(&mut reader, button(at, pressed));
            copied += out.platform_output.commands.len();
        }
        frame(&mut reader, vec![]);
        assert!(reader.bar.is_none(), "{name}");
        assert_eq!(copied, usize::from(name == "Copy"));
        assert_eq!(reader.think.take().is_some(), name == "Add Thought");
        assert!(reader.dictionary.word.is_empty());
        reader.shut.as_mut().unwrap().1 = Instant::now() - Duration::from_millis(500);
        frame(&mut reader, vec![Event::PointerMoved(at + vec2(1., 0.))]);
        assert!(!reader.dictionary.word.is_empty(), "{name}");
    }
}

#[test]
fn passage_travels_from_the_page_to_the_library_and_back() {
    use eframe::App as _;
    type Texts = Vec<(String, Rect)>;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let line = |n: usize| format!("Garden {n:02} grows slowly beside the wall and the well.");
    let body: String = (0..90).map(|n| format!("<p>{}</p>", line(n))).collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let folder = fs::read_dir(root.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.is_dir())
        .unwrap();
    let late = "SELECT strftime('%H%M%S','now','localtime')>='235950'";
    if lib.db.query_row(late, [], |r| r.get(0)).unwrap() {
        std::thread::sleep(Duration::from_secs(12));
    }
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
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
        "Inter",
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
    let mut time = 0.;
    let mut run = |app: &mut App, events: Vec<Event>, ready: &dyn Fn(&App, &Texts) -> bool| {
        let begun = Instant::now();
        if matches!(events[..], [Event::PointerMoved(_)]) {
            time += 1.;
        }
        let mut events = Some(events);
        loop {
            std::thread::sleep(Duration::from_millis(4));
            time += 0.01;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                time: Some(time),
                focused: true,
                events: events.take().unwrap_or_default(),
                ..Default::default()
            };
            let texts: Texts = ctx
                .run(input, |ctx| app.update(ctx, &mut frame))
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => Some((
                        t.galley.text().trim().to_owned(),
                        Rect::from_min_size(t.pos, t.galley.size()),
                    )),
                    _ => None,
                })
                .filter(|(_, r)| r.top() > -40. && r.top() < 790.)
                .collect();
            assert!(app.error.is_empty(), "{}", app.error);
            if ready(app, &texts) {
                return texts;
            }
            assert!(begun.elapsed() < Duration::from_secs(30), "{texts:?}");
        }
    };
    let find = |texts: &Texts, name: &str| texts.iter().find(|t| t.0 == name).map(|t| t.1);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let key = |key| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .to_vec()
    };
    let place = |app: &App| {
        let lib = app.lib.as_ref().unwrap();
        lib.db
            .query_row("SELECT anchor,shift,progress FROM books", [], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                ))
            })
            .unwrap()
    };
    let stored = || {
        let volume = Connection::open(folder.join("metadata.db")).unwrap();
        let mut rows = volume
            .prepare("SELECT words,thoughts FROM passages ORDER BY start")
            .unwrap();
        rows.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect::<Vec<_>>()
    };

    run(&mut app, vec![], &|_, _| true);
    run(&mut app, key(Key::ArrowDown), &|_, _| true);
    run(&mut app, key(Key::Enter), &|_, t| {
        find(t, &line(3)).is_some()
    });
    app.reader.as_mut().unwrap().opened -= Duration::from_secs(1);
    for (n, first, last) in [(3, 2., 0.55), (5, 200., 0.8)] {
        let texts = run(&mut app, vec![], &|_, t| find(t, &line(n)).is_some());
        let area = find(&texts, &line(n)).unwrap();
        let from = pos2(area.left() + first, area.center().y);
        let to = pos2(area.left() + area.width() * last, area.center().y);
        for event in [
            Event::PointerMoved(from),
            button(from, true),
            Event::PointerMoved(to),
            button(to, false),
        ] {
            run(&mut app, vec![event], &|_, _| true);
        }
        let texts = run(&mut app, vec![], &|_, t| find(t, "Keep").is_some());
        if n == 3 {
            let at = find(&texts, "Keep").unwrap().center();
            run(&mut app, vec![Event::PointerMoved(at)], &|_, _| true);
            run(&mut app, vec![button(at, true)], &|_, _| true);
            run(&mut app, vec![button(at, false)], &|_, t| {
                find(t, "Keep").is_none()
            });
            assert!(app.reader.is_some() && app.note.is_none());
        } else {
            let mut events = key(Key::N);
            events.insert(1, Event::Text("n".into()));
            run(&mut app, events, &|_, t| {
                find(t, "Add a thought…").is_some()
            });
            let typed = vec![Event::Text("First view".into())];
            run(&mut app, typed, &|_, t| find(t, "First view").is_some());
            run(&mut app, key(Key::Escape), &|app, _| app.note.is_none());
            assert!(app.reader.is_some());
        }
    }
    let rows = stored();
    assert_eq!(rows.len(), 2);
    for (row, n) in rows.iter().zip([3, 5]) {
        let line = line(n);
        let at = line.find(&row.0).unwrap();
        assert_eq!(at == 0, n == 3, "{row:?}");
        assert!(at == 0 || line.as_bytes()[at - 1] == b' ', "{row:?}");
        let next = line.as_bytes()[at + row.0.len()];
        assert!(row.0.len() > 15 && !next.is_ascii_alphanumeric());
    }
    assert_eq!(rows[0].1, "[]");
    assert_eq!(rows[1].1, format!("[[{today},\"First view\"]]"));

    for _ in 0..3 {
        run(&mut app, key(Key::PageDown), &|_, _| true);
    }
    let top = |texts: &Texts| {
        texts
            .iter()
            .filter(|t| t.0.contains("grows slowly") && t.1.top() > 0.)
            .map(|t| (t.0.clone(), t.1.top()))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    };
    let texts = run(&mut app, vec![], &|_, t| {
        find(t, &line(3)).is_none() && top(t).is_some()
    });
    let resting = top(&texts).unwrap();
    run(&mut app, vec![], &|app, _| {
        place(app).2.is_some_and(|p| p > 0.05)
    });
    let texts = run(&mut app, key(Key::Escape), &|_, t| {
        find(t, "Library").is_some() && find(t, "Notebook").is_some()
    });
    assert!(app.reader.is_none() && find(&texts, "From Your Notebook").is_none());
    let saved = place(&app);

    let lib = app.lib.as_mut().unwrap();
    let mut list = lib.books[0].passages.clone();
    list[0].kept = today - 7;
    lib.update(id, Change::Passages(list)).unwrap();
    let mut click = |app: &mut App, name: &str, ready: &dyn Fn(&App, &Texts) -> bool| {
        for (label, sent) in [("Esc", Key::Escape), ("Down", Key::ArrowDown)] {
            if name == label {
                return run(app, key(sent), ready);
            }
        }
        let texts = run(app, vec![], &|app, t| {
            find(t, name).is_some() && app.fade.is_empty()
        });
        let at = find(&texts, name).unwrap().center();
        run(app, vec![Event::PointerMoved(at)], &|_, _| true);
        for (_, shown) in app.shown.values_mut() {
            *shown -= Duration::from_secs(1);
        }
        run(app, vec![button(at, true)], &|_, _| true);
        let texts = run(app, vec![button(at, false)], ready);
        if let Some(reader) = &mut app.reader {
            reader.opened -= Duration::from_secs(1);
        }
        texts
    };
    let [first, second] = [&rows[0].0, &rows[1].0];
    click(&mut app, first, &|_, t| {
        find(t, "What do you think now?").is_some()
    });
    app.note.as_mut().unwrap().thoughts[0].1 = "Second view".into();
    let texts = click(&mut app, "Open in Book", &|_, t| {
        find(t, &line(3)).is_some_and(|r| r.top() > 40. && r.bottom() < 740.)
    });
    assert!(find(&texts, "What do you think now?").is_none() && app.note.is_none());
    assert_eq!(stored()[0].1, format!("[[{today},\"Second view\"]]"));
    assert_eq!(place(&app), saved);
    let back = format!("Back to {:.0}%", (saved.2.unwrap() * 100.).round());
    let texts = click(&mut app, &back, &|_, t| top(t).as_ref() == Some(&resting));
    assert!(find(&texts, &line(3)).is_none());
    click(&mut app, "Esc", &|app, _| app.reader.is_none());
    assert_eq!(place(&app), saved);

    let texts = click(&mut app, "Notebook", &|_, t| find(t, second).is_some());
    let heights = [first, "Second view", second, "First view"].map(|name| {
        let row = find(&texts, name);
        row.unwrap_or_else(|| panic!("{name}: {texts:?}")).top()
    });
    assert!(heights.is_sorted(), "{heights:?}");
    let texts = click(&mut app, second, &|_, t| {
        find(t, &line(5)).is_some_and(|r| r.top() > 40. && r.bottom() < 740.)
    });
    let before = find(&texts, &line(5)).unwrap().top();
    let since = Instant::now();
    click(&mut app, "Down", &|_, t| {
        find(t, &line(5)).is_some_and(|r| r.top() < before)
            && since.elapsed() > Duration::from_millis(600)
    });
    click(&mut app, "Esc", &|app, t| {
        app.reader.is_none() && find(t, second).is_some()
    });
    assert_eq!(place(&app), saved);
    click(&mut app, second, &|app, t| {
        app.reader.is_some() && find(t, &line(5)).is_some()
    });
    click(&mut app, &line(5), &|_, t| find(t, "First view").is_some());
    click(&mut app, "Remove Passage…", &|_, t| {
        find(t, "Remove this passage?").is_some()
    });
    assert_eq!(stored().len(), 2);
    click(&mut app, "Remove", &|app, _| app.note.is_none());
    let left = stored();
    assert_eq!(left.len(), 1);
    assert_eq!(&left[0].0, first);
    click(&mut app, "Esc", &|app, t| {
        app.reader.is_none() && find(t, first).is_some() && find(t, second).is_none()
    });
    click(&mut app, "Library", &|app, t| {
        app.notebook.is_none() && find(t, "Last Read").is_some()
    });
    assert_eq!(place(&app), saved);
    click(&mut app, "Quiet Garden", &|_, t| {
        top(t).as_ref() == Some(&resting)
    });
    assert_eq!(place(&app), saved);
}

#[test]
fn fast_drag_keeps_everything_up_to_the_release() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let words = "Slow roots drink the patient rain and hold the hill together.";
    fs::write(
        &path,
        STORY.replace("First &amp; <emphasis>last</emphasis>.", words),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut frame = |events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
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
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let area = frame(vec![])
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == words => {
                Some(t.galley.rect.translate(t.pos.to_vec2()))
            }
            _ => None,
        })
        .unwrap();
    let [from, to] = [area.left() + 1., area.right() + 40.].map(|x| pos2(x, area.center().y));
    frame(vec![Event::PointerMoved(from), button(from, true)]);
    frame(vec![Event::PointerMoved(to), button(to, false)]);
    frame(vec![Event::Key {
        key: Key::H,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    let kept: Vec<_> = lib.books[0].passages.iter().map(|p| &p.words).collect();
    assert_eq!(kept, [words]);
}

#[test]
fn one_damaged_copy_never_costs_passages_or_books() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let kept: Vec<_> = (0..6)
        .map(|i| Passage {
            start: i * 10,
            stop: i * 10 + 5,
            words: format!("{i} words by the river ").repeat(if i == 3 { 230 } else { 100 }),
            thoughts: vec![(20000, format!("{i} thought ").repeat(60))],
            kept: 20000,
            seen: 0,
            resting: false,
        })
        .collect();
    lib.update(id, Change::Passages(kept.clone())).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    drop(lib);
    let files = [root.path().join("library.db"), meta];
    let good = files.each_ref().map(|file| fs::read(file).unwrap());
    let thoughts = |file: &PathBuf| -> Vec<String> {
        Connection::open(file)
            .unwrap()
            .prepare("SELECT thoughts FROM passages ORDER BY start")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let expected = thoughts(&files[0]);
    for (n, file) in files.iter().enumerate() {
        let word = good[n].windows(9).position(|w| w == b"3 thought").unwrap();
        let pages = good[n].len() / 4096;
        for page in 0..=pages {
            let mut bad = good[n].clone();
            if page == pages {
                bad[word] ^= 0x80;
            } else {
                let fill = if page % 2 == 0 { 0 } else { 65 };
                bad[page * 4096..(page + 1) * 4096].fill(fill);
            }
            fs::write(file, &bad).unwrap();
            let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
            assert!(lib.books[0].passages == kept, "{page} {file:?}");
            let list = lib.books[0].passages.clone();
            let saved = lib.update(id, Change::Passages(list));
            if let Some(damaged) = lib.recovered.take() {
                fs::remove_file(damaged).unwrap();
            }
            drop(lib);
            if (n, page) == (0, 1) {
                assert!(saved.is_err() && fs::read(&files[1]).unwrap() == good[1]);
                fs::write(file, &good[n]).unwrap();
                continue;
            }
            saved.unwrap();
            for file in &files {
                assert_eq!(thoughts(file), expected, "{page}");
            }
            for (file, bytes) in files.iter().zip(&good) {
                fs::write(file, bytes).unwrap();
            }
        }
    }
    for file in &files {
        Connection::open(file)
            .unwrap()
            .execute_batch(
                "UPDATE passages SET stop='x' WHERE start=10;
                UPDATE passages SET words=x'ff' WHERE start=20;
                UPDATE passages SET start=-1 WHERE start=30;",
            )
            .unwrap();
    }
    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
    let starts: Vec<_> = lib.books[0].passages.iter().map(|p| p.start).collect();
    assert_eq!(starts, [0, 40, 50]);
}

#[test]
fn passages_missing_from_one_file_return_from_the_other() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let passage = |start: usize, thoughts: &[&str]| Passage {
        start,
        stop: start + 5,
        words: format!("At {start}"),
        thoughts: thoughts.iter().map(|t| (20000, t.to_string())).collect(),
        kept: 20000,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage(3, &["Early"])]))
        .unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    drop(lib);
    let files = [root.path().join("library.db"), meta];
    let older = files.each_ref().map(|file| fs::read(file).unwrap());
    let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
    let newer = vec![passage(3, &["Early", "Late"]), passage(12, &["Second"])];
    lib.update(id, Change::Passages(newer.clone())).unwrap();
    drop(lib);
    let latest = files.each_ref().map(|file| fs::read(file).unwrap());
    for (n, other) in [(0, 1), (1, 0)] {
        for damage in ["older", "without passages"] {
            if damage == "older" {
                fs::write(&files[n], &older[n]).unwrap();
            } else {
                Connection::open(&files[n])
                    .unwrap()
                    .execute_batch("DROP TABLE passages")
                    .unwrap();
            }
            let lib = Library::open(home.path(), root.path(), None, true).unwrap();
            assert_eq!(lib.books[0].passages, newer, "{damage} {n}");
            drop(lib);
            fs::remove_file(&files[other]).unwrap();
            let lib = Library::open(home.path(), root.path(), None, true).unwrap();
            assert_eq!(
                lib.books[0].passages, newer,
                "{damage} {n}, other file lost"
            );
            drop(lib);
            for (file, bytes) in files.iter().zip(&latest) {
                fs::write(file, bytes).unwrap();
            }
        }
    }
    let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
    lib.update(id, Change::Passages(vec![])).unwrap();
    drop(lib);
    for file in &files {
        fs::remove_file(file).unwrap();
        let lib = Library::open(home.path(), root.path(), None, true).unwrap();
        assert!(lib.books[0].passages.is_empty());
    }
}

#[test]
fn reading_on_from_a_visit_is_saved_on_every_way_out() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..500)
        .map(|n| format!("<p>Row {n} holds a quiet garden by the river.</p>"))
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    let away = meta.with_extension("away");
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let frame = |reader: &mut Reader, lib: &mut Library, width: f32, events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 700.))),
            focused: true,
            events,
            ..Default::default()
        };
        let mut failed = false;
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let shown = reader.show(ui, lib, &mut Appearance::default(), true, true, false);
                failed |= shown.is_err();
            });
        });
        failed
    };
    fs::write(&path, STORY).unwrap();
    let other = lib.import(&path).unwrap();
    let place = |lib: &Library| -> (i64, f64) {
        lib.db
            .query_row("SELECT anchor,progress FROM books WHERE id=?", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap()
    };
    for (pages, way) in [
        (6, "at once"),
        (6, "resized"),
        (6, "reconnected"),
        (6, "disconnected"),
        (1, "at once"),
    ] {
        lib.update(id, Change::Position(1000, -5., 0.05)).unwrap();
        lib.update(other, Change::Open).unwrap();
        let old = place(&lib);
        let mut reader = Reader::new(&lib, id, Some(9000)).unwrap();
        frame(&mut reader, &mut lib, 900., vec![]);
        let lost = way.ends_with("connected");
        if lost {
            fs::rename(&meta, &away).unwrap();
        }
        for _ in 0..pages {
            let events = [true, false].map(|pressed| Event::Key {
                key: Key::PageDown,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            frame(&mut reader, &mut lib, 900., events.to_vec());
        }
        if way == "resized" {
            frame(&mut reader, &mut lib, 700., vec![]);
        }
        let began = Instant::now();
        while lost && !frame(&mut reader, &mut lib, 900., vec![]) {
            assert!(began.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
        if way == "disconnected" {
            assert!(reader.save(&mut lib).is_err());
        }
        if lost {
            fs::rename(&away, &meta).unwrap();
        }
        reader.save(&mut lib).unwrap();
        assert_eq!(place(&lib).0 > 9000, pages > 1, "{way}");
        assert_eq!(place(&lib) == old, pages == 1, "{way}");
        assert_eq!(lib.books[0].id == id, pages > 1, "{way}");
    }
}

#[test]
fn saves_never_delete_passages_from_another_window() {
    let homes = [tempdir().unwrap(), tempdir().unwrap()];
    let root = tempdir().unwrap();
    let path = homes[0].path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut first = Library::open(homes[0].path(), root.path(), None, false).unwrap();
    let id = first.import(&path).unwrap();
    let mut second = Library::open(homes[1].path(), root.path(), None, false).unwrap();
    let passage = |start: usize| Passage {
        start,
        stop: start + 2,
        words: format!("At {start}"),
        thoughts: vec![(20000, "Mine".into())],
        kept: 20000,
        seen: 0,
        resting: false,
    };
    second
        .update(id, Change::Passages(vec![passage(12)]))
        .unwrap();
    first
        .update(id, Change::Passages(vec![passage(3), passage(20)]))
        .unwrap();
    let meta = first.books[0].dir.join("metadata.db");
    Connection::open(&meta)
        .unwrap()
        .execute(
            "INSERT INTO passages SELECT 30,32,words,thoughts,kept,seen,resting FROM passages WHERE start=12",
            [],
        )
        .unwrap();
    first
        .update(id, Change::Passages(vec![passage(20)]))
        .unwrap();
    for (file, expected) in [
        (root.path().join("library.db"), "12,20"),
        (meta, "12,20,30"),
    ] {
        let starts: String = Connection::open(&file)
            .unwrap()
            .query_row("SELECT group_concat(start) FROM passages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(starts, expected, "{file:?}");
    }
    drop((first, second));
    let lib = Library::open(homes[0].path(), root.path(), None, true).unwrap();
    let starts: Vec<_> = lib.books[0].passages.iter().map(|p| p.start).collect();
    assert_eq!(starts, [12, 20, 30]);
}

#[test]
fn failed_thoughts_are_saved_again_without_typing() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let rows = format!("{}</section>", "<p>Row</p>".repeat(60));
    fs::write(&path, STORY.replace("</section>", &rows)).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let passage = Passage {
        start: 12,
        stop: 24,
        words: "First & last".into(),
        thoughts: vec![],
        kept: 9000,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage])).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    let away = meta.with_extension("away");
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
        "Inter",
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
    let mut run = |app: &mut App, close: bool, events: Vec<Event>| {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        if close {
            let port = input.viewports.entry(ViewportId::ROOT).or_default();
            port.events.push(ViewportEvent::Close);
        }
        ctx.run(input, |ctx| app.update(ctx, &mut frame))
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let [escape, down] = [Key::Escape, Key::PageDown].map(|key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    let due = |app: &mut App| {
        let note = app.note.as_mut().unwrap();
        assert!(note.typed.is_some());
        note.typed = Instant::now().checked_sub(Duration::from_secs(1));
        if let Some(retry) = &mut note.retry {
            assert!(*retry > Instant::now() + Duration::from_secs(5));
            *retry = Instant::now();
        }
    };
    app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
    for _ in 0..3 {
        run(&mut app, false, vec![]);
    }
    run(&mut app, false, vec![Event::Text("Slower now".into())]);
    fs::rename(&meta, &away).unwrap();
    due(&mut app);
    run(&mut app, false, vec![]);
    assert!(matches!(app.dialog, Dialog::Leave(false)));
    run(&mut app, false, vec![escape]);
    for _ in 0..2 {
        assert!(matches!(app.dialog, Dialog::None) && app.error.is_empty());
        due(&mut app);
        run(&mut app, false, vec![]);
    }
    run(&mut app, true, vec![]);
    for _ in 0..2 {
        assert!(matches!(app.dialog, Dialog::Leave(true)));
        due(&mut app);
        run(&mut app, false, vec![]);
        let retry = &mut app.note.as_mut().unwrap().retry;
        assert!(retry.is_some_and(|t| t <= Instant::now()));
        *retry = Some(Instant::now() + Duration::from_secs(10));
    }
    app.dialog = Dialog::None;
    app.error.clear();
    fs::rename(&away, &meta).unwrap();
    run(&mut app, false, vec![]);
    assert!(app.note.as_ref().unwrap().typed.is_some());
    due(&mut app);
    run(&mut app, false, vec![]);
    let note = app.note.as_ref().unwrap();
    assert!(note.typed.is_none() && note.retry.is_none());
    let thoughts: String = Connection::open(&meta)
        .unwrap()
        .query_row("SELECT thoughts FROM passages", [], |r| r.get(0))
        .unwrap();
    assert!(thoughts.contains("Slower now"));
    app.note = None;
    app.reader = Some(Reader::new(app.lib.as_ref().unwrap(), id, None).unwrap());
    run(&mut app, false, vec![]);
    fs::rename(&meta, &away).unwrap();
    for (event, question) in [
        (down, "Couldn’t save your place"),
        (Event::Text("!".into()), "Couldn’t save your thought"),
    ] {
        if question.ends_with("place") {
            run(&mut app, false, vec![event]);
            app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
        } else {
            for _ in 0..3 {
                run(&mut app, false, vec![]);
            }
            run(&mut app, false, vec![event]);
        }
        run(&mut app, true, vec![]);
        assert!(matches!(app.dialog, Dialog::Leave(true)), "{question}");
        let began = Instant::now();
        while !run(&mut app, false, vec![]).iter().any(|t| t == question) {
            assert!(began.elapsed() < Duration::from_secs(30), "{question}");
            std::thread::sleep(Duration::from_millis(4));
        }
        app.dialog = Dialog::None;
        app.error.clear();
    }
}

#[test]
fn jumping_around_during_a_visit_keeps_the_saved_place() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..500)
        .map(|n| format!("<p>Row {n} holds a quiet garden by the river.</p>"))
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(id, Change::Position(1000, -5., 0.05)).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let frame = |reader: &mut Reader, lib: &mut Library, width: f32, events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 700.))),
            focused: true,
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        });
        out.shapes.iter().any(
            |s| matches!(&s.shape, Shape::Text(t) if t.galley.text().starts_with("Back to 5%")),
        )
    };
    let place = |lib: &Library| -> (i64, f64, f64) {
        lib.db
            .query_row("SELECT anchor,progress,opened FROM books", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap()
    };
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let key = |key| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .to_vec()
    };
    let rest = |reader: &mut Reader, lib: &mut Library| {
        for _ in 0..70 {
            std::thread::sleep(Duration::from_millis(5));
            frame(reader, lib, 900., vec![]);
        }
    };
    let old = place(&lib);
    for (way, at) in [
        ("progress line", pos2(800., 699.)),
        ("scroll bar", pos2(896., 500.)),
        ("end", Pos2::ZERO),
        ("home", Pos2::ZERO),
    ] {
        let mut reader = Reader::new(&lib, id, Some(9000)).unwrap();
        for _ in 0..2 {
            frame(&mut reader, &mut lib, 900., vec![Event::PointerMoved(at)]);
        }
        if way == "end" || way == "home" {
            let name = if way == "end" { Key::End } else { Key::Home };
            frame(&mut reader, &mut lib, 900., key(name));
        } else {
            for pressed in [true, false] {
                frame(&mut reader, &mut lib, 900., vec![press(at, pressed)]);
            }
        }
        rest(&mut reader, &mut lib);
        assert_eq!(place(&lib), old, "{way}");
        assert!(frame(&mut reader, &mut lib, 900., vec![]), "{way}");
        frame(&mut reader, &mut lib, 760., vec![]);
        frame(&mut reader, &mut lib, 900., vec![]);
        reader.save(&mut lib).unwrap();
        assert_eq!(place(&lib), old, "{way}");
        if way == "progress line" {
            for _ in 0..2 {
                frame(&mut reader, &mut lib, 900., key(Key::PageUp));
            }
            reader.save(&mut lib).unwrap();
            assert_eq!(place(&lib), old);
            for _ in 0..3 {
                frame(&mut reader, &mut lib, 900., key(Key::PageUp));
            }
            reader.save(&mut lib).unwrap();
            let new = place(&lib);
            assert!(new.1 > 0.5 && new.1 < 0.95 && new.2 > old.2, "{new:?}");
            lib.update(id, Change::Position(1000, -5., 0.05)).unwrap();
            lib.db
                .execute("UPDATE books SET opened=?", [old.2])
                .unwrap();
        }
    }
}

#[test]
fn a_thought_survives_composing_and_a_closing_key() {
    use eframe::App as _;
    for case in [
        "compose", "commit", "escape", "press", "done", "space", "typing", "erase", "tab", "enter",
        "wheel",
    ] {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        fs::write(&path, STORY).unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
        let passage = Passage {
            start: 0,
            stop: 7,
            words: "Chapter".into(),
            thoughts: vec![(1, "Old".to_owned()); usize::from(case == "tab")],
            kept: 1,
            seen: 0,
            resting: false,
        };
        lib.update(id, Change::Passages(vec![passage])).unwrap();
        let mut reader = Reader::open(&mut lib, id).unwrap();
        reader.noted = Some(0);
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
        app.reader = Some(reader);
        app.note = Note::new(app.lib.as_ref().unwrap(), id, 0);
        let ctx = Context::default();
        let mut fonts = FontDefinitions::default();
        for name in [
            "Display",
            "Inter",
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
        let mut time = 0.;
        let mut run = |app: &mut App, events: Vec<Event>| {
            time += 0.5;
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                time: Some(time),
                focused: true,
                events,
                ..Default::default()
            };
            app.raw_input_hook(&ctx, &mut input);
            let shapes = ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes;
            let mut stack: Vec<Shape> = shapes.into_iter().map(|s| s.shape).collect();
            let mut done = None;
            while let Some(shape) = stack.pop() {
                match shape {
                    Shape::Vec(list) => stack.extend(list),
                    Shape::Text(t) if t.galley.text() == "Done" => {
                        done = Some(t.pos + t.galley.size() / 2.);
                    }
                    _ => {}
                }
            }
            done
        };
        let key = |key| Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for _ in 0..3 {
            run(&mut app, vec![]);
        }
        let done = run(&mut app, vec![Event::Text("one ".into())]);
        let two = Event::Text("two".into());
        for events in match case {
            "compose" | "commit" => vec![
                vec![
                    Event::Ime(ImeEvent::Enabled),
                    Event::Ime(ImeEvent::Preedit("ni".into())),
                ],
                if case == "compose" {
                    vec![key(Key::Escape), Event::Ime(ImeEvent::Disabled)]
                } else {
                    vec![
                        key(Key::Enter),
                        Event::Ime(ImeEvent::Commit("two".into())),
                        Event::Ime(ImeEvent::Disabled),
                    ]
                },
            ],
            "escape" => vec![vec![two, key(Key::Escape)]],
            "press" => vec![vec![two, press(pos2(1100., 700.), true)]],
            "space" => vec![vec![
                two,
                key(Key::Escape),
                key(Key::Space),
                Event::Text(" ".into()),
            ]],
            "typing" => vec![vec![
                two,
                press(pos2(1100., 700.), true),
                Event::Text("j".into()),
            ]],
            "erase" => vec![vec![
                key(Key::Backspace),
                key(Key::Backspace),
                key(Key::Escape),
            ]],
            "tab" => vec![vec![two, key(Key::Tab), Event::Text("x".into())]],
            "enter" => vec![vec![
                two,
                Event::Key {
                    key: Key::Enter,
                    physical_key: Some(Key::Enter),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers {
                        ctrl: true,
                        command: true,
                        ..Modifiers::NONE
                    },
                },
            ]],
            "wheel" => {
                std::thread::sleep(Duration::from_millis(320));
                vec![vec![
                    two,
                    Event::PointerMoved(pos2(1100., 700.)),
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Line,
                        delta: vec2(0., -1.),
                        modifiers: Modifiers::NONE,
                    },
                ]]
            }
            _ => {
                let at = done.unwrap();
                vec![vec![
                    two,
                    Event::PointerMoved(at),
                    press(at, true),
                    press(at, false),
                ]]
            }
        } {
            run(&mut app, events);
        }
        for _ in 0..2 {
            run(&mut app, vec![]);
        }
        let open = matches!(case, "compose" | "commit" | "tab");
        assert_eq!(app.note.is_some(), open, "{case}");
        let thoughts = match &app.note {
            Some(note) => &note.thoughts,
            None => &app.lib.as_ref().unwrap().books[0].passages[0].thoughts,
        };
        let [first, last] = [thoughts.first(), thoughts.last()].map(|t| t.unwrap().1.as_str());
        match case {
            "compose" => assert!(last.starts_with("one ")),
            "erase" => assert_eq!(last, "on"),
            "tab" => assert_eq!((first.len(), last), (4, "one two"), "{first}"),
            _ => assert_eq!(last, "one two", "{case}"),
        }
    }
}

#[test]
fn one_long_escape_closes_one_thing() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let passage = Passage {
        start: 0,
        stop: 7,
        words: "Chapter".into(),
        thoughts: vec![],
        kept: 1,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage])).unwrap();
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
        "Inter",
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
    let mut time = 0.;
    let mut run = |app: &mut App, events: Vec<Event>| {
        time += 0.1;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        app.raw_input_hook(&ctx, &mut input);
        let _ = ctx.run(input, |ctx| app.update(ctx, &mut frame));
    };
    let [down, up] = [true, false].map(|pressed| Event::Key {
        key: Key::Escape,
        physical_key: Some(Key::Escape),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    let composing = Event::Ime(ImeEvent::Preedit("ni".into()));
    for way in [
        "held",
        "released",
        "refocused",
        "composed",
        "abandoned",
        "emptied",
    ] {
        let lib = app.lib.as_mut().unwrap();
        app.notebook = Some(Notebook::new());
        app.reader = Some(Reader::open(lib, id).unwrap());
        app.reader.as_mut().unwrap().noted = Some(0);
        app.note = Note::new(lib, id, 0);
        for _ in 0..3 {
            run(&mut app, vec![up.clone()]);
        }
        if way == "composed" {
            run(&mut app, vec![composing.clone()]);
            run(&mut app, vec![down.clone(), Event::Ime(ImeEvent::Disabled)]);
            for _ in 0..5 {
                run(&mut app, vec![down.clone()]);
            }
            assert!(app.note.is_some());
            run(&mut app, vec![up.clone()]);
        }
        if way == "emptied" {
            run(&mut app, vec![composing.clone()]);
            run(&mut app, vec![Event::Ime(ImeEvent::Preedit("".into()))]);
        }
        run(&mut app, vec![down.clone()]);
        for _ in 0..5 {
            run(&mut app, vec![down.clone()]);
        }
        assert!(app.note.is_none() && app.reader.is_some(), "{way}");
        match way {
            "released" | "composed" | "emptied" => {
                run(&mut app, vec![up.clone(), down.clone()]);
            }
            "refocused" => {
                run(&mut app, vec![Event::WindowFocused(false)]);
                run(&mut app, vec![down.clone()]);
            }
            "abandoned" => {
                run(&mut app, vec![up.clone(), composing.clone()]);
                run(&mut app, vec![down.clone()]);
            }
            _ => {
                assert!(app.notebook.is_some());
                continue;
            }
        }
        run(&mut app, vec![]);
        assert!(app.reader.is_none() && app.notebook.is_some(), "{way}");
    }
}

#[test]
fn escape_during_a_glide_closes_only_the_selection() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let rows = "<p>Slow roots drink the patient rain.</p>".repeat(90);
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &rows),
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
    app.launch = Entrance::DURATION;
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
        let _ = ctx.run(input, |ctx| app.update(ctx, &mut frame));
    };
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let escape = [true, false].map(|pressed| Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    let [from, to] = [pos2(200., 300.), pos2(420., 420.)];
    run(&mut app, vec![Event::PointerMoved(from)]);
    app.reader.as_mut().unwrap().opened -= Duration::from_secs(1);
    run(&mut app, vec![press(from, true)]);
    run(&mut app, vec![Event::PointerMoved(to)]);
    run(
        &mut app,
        vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., -3.),
            modifiers: Modifiers::NONE,
        }],
    );
    run(&mut app, vec![press(to, false)]);
    assert_eq!(app.reader.as_ref().unwrap().bar, Some(Rect::NOTHING));
    run(&mut app, escape.to_vec());
    assert!(app.reader.as_ref().is_some_and(|r| r.bar.is_none()));
    run(&mut app, escape.to_vec());
    assert!(app.reader.is_none());
}

#[test]
fn notebook_rests_on_whole_pixels_at_every_scale() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let list = (0..30)
        .map(|n| Passage {
            start: n * 100,
            stop: n * 100 + 50,
            words: format!("Words {n}"),
            thoughts: vec![],
            kept: 20000,
            seen: 0,
            resting: false,
        })
        .collect();
    lib.update(id, Change::Passages(list)).unwrap();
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
    let list = app.lib.as_ref().unwrap().books[0].passages.clone();
    for ratio in [1f32, 1.05, 1.1, 1.25, 1.3, 1.35, 1.5, 1.67, 1.75, 2.25] {
        let lib = app.lib.as_mut().unwrap();
        lib.update(id, Change::Passages(list.clone())).unwrap();
        app.notebook = Some(Notebook::new());
        let ctx = Context::default();
        let mut fonts = FontDefinitions::default();
        for name in [
            "Display", "Strong", "SemiBold", "Medium", "Icons", "Inter", "Regular",
        ] {
            let family = fonts.families[&FontFamily::Proportional].clone();
            fonts.families.insert(FontFamily::Name(name.into()), family);
        }
        ctx.set_fonts(fonts);
        let mut frame = eframe::Frame::_new_kittest();
        let mut run = |app: &mut App, events: Vec<Event>| {
            app.notebook.as_mut().unwrap().at -= Duration::from_millis(5);
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                focused: true,
                events,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(ratio);
            let shapes = ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes;
            let mut tops = shapes.iter().filter_map(|s| match &s.shape {
                Shape::Rect(r) if r.rect.width() == 3. => Some(r.rect.top()),
                _ => None,
            });
            tops.next().zip(tops.next_back())
        };
        run(&mut app, vec![]);
        run(&mut app, vec![]);
        let end = [true, false].map(|pressed| Event::Key {
            key: Key::End,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        run(&mut app, end.to_vec());
        let mut frames = 0;
        while app.notebook.as_ref().unwrap().scroll.4 {
            run(&mut app, vec![]);
            frames += 1;
            assert!(frames < 500, "{ratio}");
        }
        let place = app.notebook.as_ref().unwrap().scroll.0 * ratio;
        assert!(frames > 5 && place > 500., "{ratio} {frames} {place}");
        assert!((place - place.round()).abs() < 0.01, "{ratio} {place}");
        let (first, last) = run(&mut app, vec![]).unwrap();
        let drift = |place: f32| {
            let moved = (place - first) * ratio;
            (moved - moved.round()).abs()
        };
        let tall = app.notebook.as_ref().unwrap().rows[24].3;
        let mut left = list.clone();
        left.remove(23);
        let lib = app.lib.as_mut().unwrap();
        lib.update(id, Change::Passages(left)).unwrap();
        let mut steady = None;
        let mut between = 0;
        let mut since = Instant::now();
        let mut late = false;
        for age in (0..180).step_by(15).map(Duration::from_millis) {
            since = since.min(Instant::now() - age);
            app.notebook.as_mut().unwrap().slide = Some((id, 2300, tall, since));
            let (above, shown) = run(&mut app, vec![]).unwrap();
            late |= since.elapsed() > age + Duration::from_millis(15);
            assert!((shown - last).abs() * ratio < 0.51, "{ratio} {age:?}");
            if app.notebook.as_ref().unwrap().slide.is_some() {
                let place = *steady.get_or_insert(shown);
                assert!((shown - place).abs() < 0.02, "{ratio} {age:?} {shown}");
                between += usize::from(drift(above) > 0.05);
            }
        }
        assert!(between > 2 || late, "{ratio} {between}");
        app.notebook.as_mut().unwrap().slide = None;
        let (above, _) = run(&mut app, vec![]).unwrap();
        assert!(drift(above) < 0.01, "{ratio} {above}");
    }
}

#[test]
fn rows_close_up_after_a_removed_passage() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let list = (0..4)
        .map(|n| Passage {
            start: n * 5,
            stop: n * 5 + 4,
            words: format!("Words {n}"),
            thoughts: vec![],
            kept: 20000,
            seen: 0,
            resting: false,
        })
        .collect();
    lib.update(id, Change::Passages(list)).unwrap();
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
    app.notebook = Some(Notebook::new());
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display", "Strong", "SemiBold", "Medium", "Icons", "Inter", "Regular",
    ] {
        let family = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut frame = eframe::Frame::_new_kittest();
    let mut time = 0.;
    let mut run = |app: &mut App, pause: f64, events: Vec<Event>| {
        time += pause;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        let mut labels = HashMap::new();
        let mut rules = vec![];
        for s in ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes {
            match s.shape {
                Shape::Text(t) => {
                    labels.insert(t.galley.text().to_owned(), t.pos + t.galley.size() / 2.);
                }
                Shape::Rect(r) if r.rect.width() == 3. => rules.push(r.rect.top()),
                _ => {}
            }
        }
        (labels, rules)
    };
    for left in [3, 2, 1, 0] {
        for _ in 0..3 {
            run(&mut app, 0.5, vec![]);
        }
        let (labels, start) = run(&mut app, 0.5, vec![]);
        assert_eq!(start.len(), left + 1);
        let row = usize::from(left > 1);
        let words = &app.lib.as_ref().unwrap().books[0].passages[row].words;
        for (label, button) in [
            (words.clone(), PointerButton::Secondary),
            ("Remove Passage".into(), PointerButton::Primary),
        ] {
            let at = if button == PointerButton::Primary {
                run(&mut app, 0.5, vec![]).0[&label]
            } else {
                labels[&label]
            };
            run(&mut app, 0.5, vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                let press = Event::PointerButton {
                    pos: at,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                run(&mut app, 0.01, vec![press]);
            }
        }
        assert_eq!(app.lib.as_ref().unwrap().books[0].passages.len(), left);
        assert_eq!(app.fade.is_empty(), left > 0);
        assert_eq!(app.notebook.as_ref().unwrap().slide.is_some(), left > 0);
        if left == 0 {
            break;
        }
        let mut path = vec![];
        run(&mut app, 0.01, vec![]);
        let slide = app.notebook.as_mut().unwrap().slide.as_mut().unwrap();
        slide.3 = Instant::now() + Duration::from_secs(60);
        let (_, still) = run(&mut app, 0.01, vec![]);
        for n in 0..left {
            let from = start[if n < row { n } else { n + 1 }];
            assert!((still[n] - from).abs() < 0.01, "{still:?} {start:?}");
        }
        let slide = app.notebook.as_mut().unwrap().slide.as_mut().unwrap();
        let began = Instant::now();
        slide.3 = began;
        path.push(run(&mut app, 0.01, vec![]).1);
        let early = began.elapsed() < Duration::from_millis(20);
        while app.notebook.as_ref().unwrap().slide.is_some() {
            std::thread::sleep(Duration::from_millis(5));
            path.push(run(&mut app, 0.01, vec![]).1);
        }
        assert!(began.elapsed() > Duration::from_millis(190));
        assert!(path.iter().all(|p| p.len() == left));
        for n in 0..left {
            let from = start[if n < row { n } else { n + 1 }];
            let near = (path[0][n] - from).abs() < 24.;
            assert!(near || !early, "{path:?} {start:?}");
            assert!(path.windows(2).all(|p| p[1][n] <= p[0][n]));
            assert!((path.last().unwrap()[n] - start[n]).abs() < 0.01);
        }
    }
}

#[test]
fn emoji_leave_their_invisible_marks_behind() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let mut app = App::new(
        home.path().into(),
        None,
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    let mut input = RawInput {
        events: vec![
            Event::Text("❤\u{fe0f}".into()),
            Event::Text("\u{fe0f}".into()),
            Event::Paste("☀\u{fe0f} all\u{fe0e} day".into()),
            Event::Ime(ImeEvent::Commit("❤\u{fe0f}".into())),
        ],
        ..Default::default()
    };
    app.raw_input_hook(&Context::default(), &mut input);
    assert_eq!(
        input.events,
        [
            Event::Text("❤".into()),
            Event::Paste("☀ all day".into()),
            Event::Ime(ImeEvent::Commit("❤".into())),
        ]
    );
}

#[test]
fn quiet_labels_stay_readable_on_every_page() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..200)
        .map(|n| format!("<p>Row {n} holds a quiet garden beside the river.</p>"))
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let src = Reader::open(&mut lib, id).unwrap().src.clone();
    let starts: Vec<usize> = (0..200)
        .map(|n| src.find(&format!("Row {n} ")).unwrap())
        .collect();
    let list = starts
        .iter()
        .enumerate()
        .map(|(n, start)| Passage {
            start: *start,
            stop: start + 3,
            words: "Row".into(),
            thoughts: vec![(20000, "Calm".to_owned()); usize::from(n != 150)],
            kept: 20000,
            seen: 0,
            resting: false,
        })
        .collect();
    lib.update(id, Change::Passages(list)).unwrap();
    lib.update(id, Change::Position(starts[190], -5., 1.))
        .unwrap();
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
        "Inter",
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
    let mut time = 0.;
    let tall = std::cell::Cell::new(800.);
    let mut run = |app: &mut App, events: Vec<Event>| {
        time += 0.4;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., tall.get()))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        let shapes = ctx.run(input, |ctx| app.update(ctx, &mut frame)).shapes;
        let mut stack: Vec<Shape> = shapes.into_iter().rev().map(|s| s.shape).collect();
        let mut flat = vec![];
        while let Some(shape) = stack.pop() {
            match shape {
                Shape::Vec(list) => stack.extend(list.into_iter().rev()),
                shape => flat.push(shape),
            }
        }
        flat
    };
    let read = |shapes: &[Shape], label: &str| {
        let blend = |page: [f32; 3], c: Color32| {
            let left = 1. - f32::from(c.a()) / 255.;
            [
                f32::from(c.r()) + page[0] * left,
                f32::from(c.g()) + page[1] * left,
                f32::from(c.b()) + page[2] * left,
            ]
        };
        let level = |rgb: [f32; 3]| {
            let [r, g, b] = rgb.map(|v| {
                let v = v / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (n, at, ink) = shapes
            .iter()
            .enumerate()
            .find_map(|(n, s)| match s {
                Shape::Text(t) if t.galley.text() == label => {
                    let own = t.galley.job.sections[0].format.color;
                    let ink = if own == Color32::PLACEHOLDER {
                        t.fallback_color
                    } else {
                        own
                    };
                    Some((n, t.pos + t.galley.size() / 2., ink))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{label}"));
        let mut page = [0.; 3];
        for shape in &shapes[..n] {
            if let Shape::Rect(r) = shape
                && r.blur_width == 0.
                && r.rect.contains(at)
            {
                page = blend(page, r.fill);
            }
        }
        let [a, b] = [level(page), level(blend(page, ink))];
        let contrast = a.max(b) / a.min(b);
        assert!(contrast >= 4.5, "{label} {contrast} on {page:?}");
        at
    };
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let dots = |shapes: &[Shape]| -> Vec<Pos2> {
        shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Circle(c) if c.radius == 3. => Some(c.center),
                _ => None,
            })
            .collect()
    };
    let mut hidden = 0;
    for (_, paper, ink) in THEMES {
        app.look.paper = paper;
        app.look.ink = ink;
        let lib = app.lib.as_mut().unwrap();
        app.reader = Some(Reader::new(lib, id, Some(starts[100])).unwrap());
        app.reader.as_mut().unwrap().dictionary.enabled = false;
        for _ in 0..3 {
            run(&mut app, vec![Event::PointerMoved(pos2(600., 5.))]);
        }
        for height in [812., 824., 836., 848., 800.] {
            tall.set(height);
            run(&mut app, vec![]);
            let shapes = run(&mut app, vec![]);
            let pill = read(&shapes, "Back to 100%");
            let place = shapes
                .iter()
                .find_map(|s| match s {
                    Shape::Rect(r) if r.corner_radius.nw == 10 && r.rect.contains(pill) => {
                        Some(r.rect)
                    }
                    _ => None,
                })
                .unwrap();
            let shown = dots(&shapes);
            assert!(shown.len() > 5);
            assert!(shown.iter().all(|p| !place.expand(4.).contains(*p)));
            let gaps = shown.windows(2).map(|p| p[1].y - p[0].y);
            hidden += usize::from(gaps.fold(0., f32::max) > 60.);
        }
        let pill = read(&run(&mut app, vec![]), "Back to 100%");
        run(&mut app, vec![Event::PointerMoved(pill)]);
        read(&run(&mut app, vec![]), "Back to 100%");
        run(&mut app, vec![press(pill, true)]);
        read(&run(&mut app, vec![]), "Back to 100%");
        run(&mut app, vec![Event::PointerMoved(pos2(600., 5.))]);
        run(&mut app, vec![press(pos2(600., 5.), false)]);
        let reader = app.reader.as_mut().unwrap();
        reader.opened -= Duration::from_secs(1);
        let [from, to] = [pos2(500., 300.), pos2(640., 300.)];
        run(&mut app, vec![Event::PointerMoved(from)]);
        run(&mut app, vec![press(from, true)]);
        run(&mut app, vec![Event::PointerMoved(to)]);
        run(&mut app, vec![press(to, false)]);
        run(&mut app, vec![]);
        std::thread::sleep(Duration::from_millis(260));
        for hint in ["H", "N"] {
            let at = read(&run(&mut app, vec![]), hint);
            run(&mut app, vec![Event::PointerMoved(at)]);
            read(&run(&mut app, vec![]), hint);
        }
    }
    assert!(hidden > 0);
    for (start, hint, reading) in [
        (starts[150], "Add a thought…", true),
        (starts[99], "What do you think now?", false),
    ] {
        let lib = app.lib.as_mut().unwrap();
        app.reader = reading.then(|| Reader::new(lib, id, Some(start)).unwrap());
        run(&mut app, vec![]);
        app.note = Note::new(app.lib.as_ref().unwrap(), id, start);
        for _ in 0..4 {
            run(&mut app, vec![]);
            std::thread::sleep(Duration::from_millis(90));
        }
        read(&run(&mut app, vec![]), hint);
    }
}

#[test]
fn notebook_dates_and_ways_back_read_right() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let dates = [
        (20810, "Today"),
        (20809, "Yesterday"),
        (20808, "21 December"),
        (20454, "1 January"),
        (20453, "31 December 2025"),
        (19782, "29 February 2024"),
    ];
    let list = dates
        .iter()
        .enumerate()
        .map(|(n, (day, _))| Passage {
            start: n,
            stop: n + 1,
            words: format!("Passage {n}"),
            thoughts: vec![(*day, "Words".into())],
            kept: 20000,
            seen: 0,
            resting: false,
        })
        .collect();
    lib.update(id, Change::Passages(list)).unwrap();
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
    app.notebook = Some(Notebook::new());
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display",
        "Inter",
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
        app.day = (20810, Some(Instant::now()));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 900.))),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.update(ctx, &mut frame))
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let shown = run(&mut app, vec![]);
    for (_, date) in dates {
        assert!(shown.iter().any(|t| t.0 == date), "{date}");
    }
    app.note = Note::new(app.lib.as_ref().unwrap(), id, 0);
    let shown = run(&mut app, vec![]);
    let at = shown.iter().find(|t| t.0 == "Notebook").unwrap().1;
    run(&mut app, vec![Event::PointerMoved(at)]);
    for pressed in [true, false, true, false] {
        let press = Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(&mut app, vec![press]);
    }
    assert!(app.note.is_none() && app.notebook.is_some());
    app.reader = Reader::new(app.lib.as_ref().unwrap(), id, Some(0)).ok();
    for (notebook, label) in [(true, " Notebook"), (false, " Library")] {
        app.notebook = notebook.then(Notebook::new);
        let mut shown = vec![];
        for _ in 0..3 {
            shown = run(&mut app, vec![Event::PointerMoved(pos2(300., 12.))]);
        }
        assert!(shown.iter().any(|t| t.0 == label), "{label}");
    }
}

#[test]
fn unsaved_thoughts_are_never_lost_in_silence() {
    use crate::library::Passage;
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
    for name in [
        "Display",
        "Inter",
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
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        let texts: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.)),
                _ => None,
            })
            .collect();
        texts
    };
    let mut click = |app: &mut App, label: &str, events: Vec<Event>| {
        for _ in 0..3 {
            run(app, vec![]);
        }
        run(app, events);
        if !matches!(app.dialog, Dialog::None) {
            std::thread::sleep(Duration::from_millis(520));
        }
        let texts = run(app, vec![]);
        let at = texts.iter().find(|t| t.0 == label).unwrap().1;
        run(app, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let press = Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            run(app, vec![press]);
        }
        run(app, vec![])
    };
    let passage = Passage {
        start: 12,
        stop: 24,
        words: "First & last".into(),
        thoughts: vec![],
        kept: 9000,
        seen: 0,
        resting: false,
    };
    let lib = app.lib.as_mut().unwrap();
    lib.update(id, Change::Passages(vec![passage])).unwrap();
    app.reader = Some(Reader::open(lib, id).unwrap());
    app.reader.as_mut().unwrap().think = Some(12);
    let typed = vec![Event::Text("First view".into())];
    click(&mut app, "Remove Passage…", typed);
    assert!(matches!(app.dialog, Dialog::Remove(_, 12)));
    click(&mut app, "Cancel", vec![]);
    let meta = app.lib.as_ref().unwrap().books[0].dir.join("metadata.db");
    let away = meta.with_extension("away");
    fs::rename(&meta, &away).unwrap();
    let texts = click(&mut app, "Done", vec![Event::Text(" and more".into())]);
    assert!(matches!(app.dialog, Dialog::Leave(false)));
    assert!(texts.iter().any(|t| t.0 == "Couldn’t save your thought"));
    assert!(
        texts
            .iter()
            .any(|t| t.0.contains("loses your latest words"))
    );
    click(&mut app, "Leave", vec![]);
    assert!(app.note.is_none() && matches!(app.dialog, Dialog::None));
    app.reader = None;
    for (label, error) in [
        ("Let It Rest", "Couldn’t save this passage"),
        ("Remove", "Couldn’t remove this passage"),
    ] {
        app.note = None;
        if label == "Remove" {
            app.dialog = Dialog::Remove(id, 12);
        } else {
            app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
        }
        click(&mut app, label, vec![]);
        assert!(app.error.starts_with(error), "{label}");
        app.error.clear();
        app.dialog = Dialog::None;
    }
    fs::rename(&away, &meta).unwrap();
    let lib = app.lib.as_mut().unwrap();
    let list = [12, 30, 50]
        .map(|start| Passage {
            start,
            stop: start + 4,
            words: format!("Words {start}"),
            thoughts: vec![(9000, "Kept".into())],
            kept: 9000,
            seen: 0,
            resting: false,
        })
        .into();
    lib.update(id, Change::Passages(list)).unwrap();
    app.dialog = Dialog::Remove(id, 30);
    click(&mut app, "Remove", vec![]);
    let left = &app.lib.as_ref().unwrap().books[0].passages;
    assert_eq!(left.iter().map(|p| p.start).collect::<Vec<_>>(), [12, 50]);
}

#[test]
fn notebook_survives_drops_closing_and_long_days() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(id, Change::Open).unwrap();
    let today: i64 = lib.db.query_row(TODAY, [], |r| r.get(0)).unwrap();
    let passage = Passage {
        start: 12,
        stop: 24,
        words: "First & last".into(),
        thoughts: vec![],
        kept: today - 30,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage])).unwrap();
    let index = root.path().join("library.db");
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
    for name in [
        "Display",
        "Inter",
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
    let mut run =
        |app: &mut App, close: bool, dropped: Option<&std::path::Path>, events: Vec<Event>| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
                focused: true,
                events,
                ..Default::default()
            };
            input
                .dropped_files
                .extend(dropped.map(|path| eframe::egui::DroppedFile {
                    path: Some(path.into()),
                    ..Default::default()
                }));
            if close {
                let port = input.viewports.entry(ViewportId::ROOT).or_default();
                port.events.push(ViewportEvent::Close);
            }
            let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
            out.viewport_output[&ViewportId::ROOT].commands.clone()
        };
    app.day = (
        today - 1,
        Instant::now().checked_sub(Duration::from_secs(61)),
    );
    app.launch = 0.2;
    run(&mut app, false, None, vec![]);
    assert_eq!((app.day.0, app.marked), (today, Some(id)));
    app.launch = 0.2;
    run(&mut app, true, None, vec![]);
    let seen: i64 = Connection::open(index)
        .unwrap()
        .query_row("SELECT seen FROM passages", [], |r| r.get(0))
        .unwrap();
    assert_eq!(seen, today);
    app.launch = Entrance::DURATION;
    let second = home.path().join("second.fb2");
    fs::write(&second, STORY.replace("Quiet Garden", "Second")).unwrap();
    app.notebook = Some(Notebook::new());
    run(&mut app, false, None, vec![]);
    run(&mut app, false, Some(&second), vec![]);
    run(&mut app, false, None, vec![]);
    assert!(app.notebook.is_none());
    assert_eq!(app.lib.as_ref().unwrap().books.len(), 2);
    let lib = app.lib.as_mut().unwrap();
    app.reader = Some(Reader::open(lib, id).unwrap());
    app.reader.as_mut().unwrap().think = Some(12);
    for _ in 0..4 {
        run(&mut app, false, None, vec![]);
    }
    let long = "Slowly now. ".repeat(800);
    run(&mut app, false, None, vec![Event::Text(long.clone())]);
    let began = app.note.as_ref().unwrap().typed.unwrap();
    std::thread::sleep(Duration::from_millis(5));
    run(&mut app, false, None, vec![Event::Text("!".into())]);
    let note = app.note.as_ref().unwrap();
    assert_eq!(note.typed, Some(began));
    assert_eq!(note.thoughts[0].1, long + "!");
    let full = Event::Key {
        key: Key::F11,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let commands = run(&mut app, false, None, vec![full]);
    assert!(commands.contains(&ViewportCommand::Fullscreen(true)));
}

#[test]
fn return_pill_waits_until_nothing_covers_the_page() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..300)
        .map(|n| format!("<p>Row {n} holds a quiet garden by the river.</p>"))
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(id, Change::Position(500, -5., 0.1)).unwrap();
    let mut reader = Reader::new(&lib, id, Some(9000)).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut frame = |active: bool, covered: bool, events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            focused: true,
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(
                        ui,
                        &mut lib,
                        &mut Appearance::default(),
                        active,
                        false,
                        covered,
                    )
                    .unwrap();
            });
        });
        ["Row ", "Back to "].map(|start| {
            out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with(start) => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
        })
    };
    frame(true, false, vec![]);
    let [row, pill] = frame(true, false, vec![]);
    let at = pill.unwrap();
    for (active, covered) in [(true, true), (false, false), (true, false)] {
        frame(active, covered, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let press = Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(active, covered, vec![press]);
        }
        std::thread::sleep(Duration::from_millis(30));
        frame(active, covered, vec![]);
        let moved = frame(active, covered, vec![])[0] != row;
        assert_eq!(moved, active && !covered);
    }
}

#[test]
fn quitting_without_a_close_request_keeps_words_and_place() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let rows = "<p>Slow roots drink the patient rain.</p>".repeat(90);
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &rows),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let passage = Passage {
        start: 12,
        stop: 24,
        words: "First & last".into(),
        thoughts: vec![],
        kept: 20000,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage])).unwrap();
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    app.launch = Entrance::DURATION;
    app.reader = Some(Reader::open(app.lib.as_mut().unwrap(), id).unwrap());
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Display",
        "Inter",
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
    let down = [true, false].map(|pressed| Event::Key {
        key: Key::PageDown,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    for events in [vec![], vec![], down.to_vec()] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            focused: true,
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.update(ctx, &mut frame));
    }
    app.note = Note::new(app.lib.as_ref().unwrap(), id, 12);
    app.note.as_mut().unwrap().thoughts[0].1 = "Slower now".into();
    app.on_exit(None);
    drop(app);
    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(lib.books[0].passages[0].thoughts[0].1, "Slower now");
    assert!(lib.books[0].progress.is_some_and(|p| p > 0.1));
}

#[test]
fn a_damaged_book_file_is_rebuilt_by_the_next_save() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let rows = "<p>Slow roots drink the patient rain.</p>".repeat(500);
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &rows),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let kept = Passage {
        start: 12,
        stop: 22,
        words: "Slow roots".into(),
        thoughts: vec![(20000, "Calm".into())],
        kept: 20000,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![kept.clone()]))
        .unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    drop(lib);
    let content = "SELECT content FROM books";
    let expected: String = Connection::open(&meta)
        .unwrap()
        .query_row(content, [], |r| r.get(0))
        .unwrap();
    let good = fs::read(&meta).unwrap();
    let mut healed = 0;
    for page in 0..good.len() / 4096 {
        let mut bad = good.clone();
        bad[page * 4096..(page + 1) * 4096].fill(0);
        fs::write(&meta, &bad).unwrap();
        let broken = Connection::open(&meta)
            .and_then(|data| data.query_row(content, [], |r| r.get::<_, String>(0)))
            .is_err();
        healed += usize::from(broken);
        let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
        lib.update(id, Change::Position(page + 1, -5., 0.5))
            .unwrap();
        assert!(lib.books[0].passages[0] == kept && lib.recovered.is_none());
        drop(lib);
        let data = Connection::open(&meta).unwrap();
        let saved: String = data.query_row(content, [], |r| r.get(0)).unwrap();
        let place: usize = data
            .query_row("SELECT anchor FROM books", [], |r| r.get(0))
            .unwrap();
        let words: String = data
            .query_row("SELECT words FROM passages", [], |r| r.get(0))
            .unwrap();
        assert_eq!((place, words), (page + 1, kept.words.clone()));
        assert!(!broken || saved == expected, "{page}");
    }
    assert!(healed > 4, "{healed}");
}

#[test]
fn files_of_different_age_join_into_the_newer_passages() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    drop(lib);
    let files = [root.path().join("library.db"), meta];
    let passage = |start: usize, stop: usize, thoughts: &[&str]| Passage {
        start,
        stop,
        words: format!("{start} to {stop}"),
        thoughts: thoughts.iter().map(|t| (20000, t.to_string())).collect(),
        kept: 20000,
        seen: 0,
        resting: false,
    };
    let rested = Passage {
        seen: 20010,
        resting: true,
        ..passage(3, 8, &[])
    };
    for (older, newer) in [
        (
            vec![passage(3, 8, &["Early"])],
            vec![passage(3, 20, &["Early", "Late"])],
        ),
        (
            vec![passage(8, 11, &["A"]), passage(14, 20, &["B"])],
            vec![passage(5, 22, &["A", "B", "C"])],
        ),
        (
            vec![passage(5, 11, &["A"]), passage(16, 22, &["B"])],
            vec![passage(5, 22, &["A", "B"])],
        ),
        (vec![passage(3, 8, &[])], vec![rested]),
        (
            vec![passage(3, 8, &["So", "So sl"])],
            vec![passage(3, 8, &["So", "So slow"])],
        ),
    ] {
        let mut stages = vec![];
        for list in [&older, &newer] {
            let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
            lib.update(id, Change::Passages(list.clone())).unwrap();
            drop(lib);
            stages.push(files.each_ref().map(|file| fs::read(file).unwrap()));
        }
        for n in [0, 1] {
            for (file, bytes) in files.iter().zip(&stages[1]) {
                fs::write(file, bytes).unwrap();
            }
            fs::write(&files[n], &stages[0][n]).unwrap();
            for lost in [None, None, Some(0), Some(1)] {
                if let Some(k) = lost {
                    fs::remove_file(&files[k]).unwrap();
                }
                let lib = Library::open(home.path(), root.path(), None, true).unwrap();
                assert_eq!(lib.books[0].passages, newer, "{n} {lost:?}");
                for file in &files {
                    let rows: usize = Connection::open(file)
                        .unwrap()
                        .query_row("SELECT count(*) FROM passages", [], |r| r.get(0))
                        .unwrap();
                    assert_eq!(rows, newer.len(), "{n} {lost:?} {file:?}");
                }
            }
        }
    }
    let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
    let list = vec![passage(2, 20, &["A"]), passage(4, 9, &["B"])];
    lib.update(id, Change::Passages(list)).unwrap();
    drop(lib);
    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(lib.books[0].passages, [passage(2, 20, &["A", "B"])]);
}

#[test]
fn a_failed_save_never_moves_the_page_of_a_visit() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body = (0..500)
        .map(|n| format!("<p>Row {n} holds a quiet garden by the river.</p>"))
        .collect::<String>();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.update(id, Change::Position(1000, -5., 0.05)).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    let away = meta.with_extension("away");
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut reader = Reader::new(&lib, id, Some(9000)).unwrap();
    let mut failures = 0;
    let mut frame = |width: f32, events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 700.))),
            focused: true,
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let shown =
                    reader.show(ui, &mut lib, &mut Appearance::default(), true, false, false);
                failures += usize::from(shown.is_err());
            });
        });
        let row = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.pos.y >= 0. => {
                    let number = t.galley.text().strip_prefix("Row ")?.split(' ').next()?;
                    number.parse::<i32>().ok()
                }
                _ => None,
            })
            .min()
            .unwrap();
        (row, failures)
    };
    frame(900., vec![]);
    let (landed, _) = frame(900., vec![]);
    fs::rename(&meta, &away).unwrap();
    for _ in 0..8 {
        let down = [true, false].map(|pressed| Event::Key {
            key: Key::PageDown,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        frame(900., down.to_vec());
    }
    let began = Instant::now();
    while frame(900., vec![]).1 == 0 {
        assert!(began.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
    let (read, _) = frame(900., vec![]);
    let (resized, _) = frame(760., vec![]);
    assert!(read > landed + 50, "{landed} {read}");
    assert!((resized - read).abs() < 3, "{read} {resized}");
}

#[test]
fn double_click_selects_the_word_under_the_pointer() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let cases: [(&str, &[&str]); 10] = [
        (
            "It is late. She waits!  Does he know?",
            &["It", "is", "late", "She", "waits", "Does", "he", "know"],
        ),
        (
            "Every garden keeps well-known time - always.",
            &["Every", "garden", "keeps", "well-known", "time", "always"],
        ),
        (
            "“Don’t go,” he said. 'Tom's hat'",
            &["Don’t", "go", "he", "said", "Tom's", "hat"],
        ),
        (
            "Куда-то ушёл е\u{301}ж, а «дом» пуст…",
            &["Куда-то", "ушёл", "е\u{301}ж", "а", "дом", "пуст"],
        ),
        (
            "Old orchard<sup>12</sup> rests on the 19<sup>th</sup> day",
            &["Old", "orchard", "12", "rests", "on", "the", "19th", "day"],
        ),
        (
            "园丁没有日历。她知道季节！",
            &["园丁没有日历", "她知道季节"],
        ),
        ("First line|second one", &["First", "line", "second", "one"]),
        ("Upper||lower", &["Upper", "lower"]),
        ("Fünf Äpfel, één café.", &["Fünf", "Äpfel", "één", "café"]),
        (
            "A long row of quiet words runs beside the river and the old wall until nobody remembers where the first of them began.",
            &["quiet", "remembers", "first", "began"],
        ),
    ];
    let body: String = cases.iter().map(|c| format!("<p>{}</p>", c.0)).collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    lib.db
        .execute(
            "UPDATE books SET content=replace(replace(content,'garden','gar'||char(173)||'den'),'|','<br/>')",
            [],
        )
        .unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut time = 0.;
    let mut frame = |wait: f64, events: Vec<Event>| {
        time += wait;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 1600.))),
            time: Some(time),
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
    let page = frame(0.01, vec![]);
    let hidden = |c: &char| *c == '\u{2060}';
    let chapter: [(&str, &[&str]); 1] = [("Chapter One", &["Chapter", "One"])];
    let [mut checked, mut ends, mut blank] = [0; 3];
    for (line, parts) in chapter.iter().chain(&cases) {
        let start: String = line.chars().take(9).take_while(|c| *c != '|').collect();
        let (pos, galley) = page
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) => {
                    let text = t.galley.text().replace('\u{2060}', "");
                    text.starts_with(&start)
                        .then(|| (t.pos.to_vec2(), t.galley.clone()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{start}"));
        let glyphs: Vec<(char, Rect)> = galley
            .rows
            .iter()
            .flat_map(|row| {
                let newline = row.ends_with_newline.then_some(('\n', Rect::NOTHING));
                let glyphs = row.glyphs.iter().map(|g| {
                    let left = pos + row.pos.to_vec2() + vec2(g.pos.x, 0.);
                    let area =
                        Rect::from_min_size(left.to_pos2(), vec2(g.advance_width, row.size.y));
                    (g.chr, area)
                });
                glyphs.chain(newline).collect::<Vec<_>>()
            })
            .filter(|g| !hidden(&g.0))
            .collect();
        let text: String = glyphs.iter().map(|g| g.0).collect();
        let mut from = 0;
        for part in parts.iter() {
            from += text[from..].find(part).unwrap();
            let first = text[..from].chars().count();
            let last = first + part.chars().count() - 1;
            from += part.len();
            for at in [
                glyphs[first].1.left_center() + vec2(1., 0.),
                glyphs[(first + last) / 2].1.center(),
                glyphs[last].1.right_center() - vec2(1., 0.),
            ] {
                frame(1., vec![Event::PointerMoved(at)]);
                for pressed in [true, false, true, false] {
                    let press = Event::PointerButton {
                        pos: at,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    };
                    frame(0.05, vec![press]);
                }
                let copied = frame(0.01, vec![Event::Copy]).platform_output.commands;
                assert!(
                    matches!(&copied[..], [OutputCommand::CopyText(s)] if s == part),
                    "{part} {at}: {copied:?}"
                );
                checked += 1;
            }
        }
        for row in &galley.rows {
            let side = pos + row.pos.to_vec2() + vec2(row.size.x + 60., row.size.y / 2.);
            let end = side.to_pos2();
            frame(1., vec![Event::PointerMoved(end)]);
            for pressed in [true, false, true, false] {
                let press = Event::PointerButton {
                    pos: end,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                frame(0.05, vec![press]);
            }
            let copied = frame(0.01, vec![Event::Copy]).platform_output.commands;
            let text = row.text().replace('\u{2060}', "");
            let part = text
                .trim_end_matches(|c: char| !c.is_alphanumeric())
                .rsplit([' ', '。'])
                .next()
                .unwrap();
            blank += usize::from(part.is_empty() && copied.is_empty());
            assert!(
                part.is_empty() && copied.is_empty()
                    || matches!(&copied[..], [OutputCommand::CopyText(s)] if s == part),
                "{part}: {copied:?}"
            );
            ends += 1;
        }
    }
    assert!(ends > 12 && blank == 1, "{ends} {blank}");
    assert!(checked > 120, "{checked}");
}

#[test]
fn dragging_after_a_double_click_adds_whole_words() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body: String = (0..60)
        .map(|n| format!("<p>Row {n} opens. Row {n} rests here. Row {n} ends.</p>"))
        .collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    reader.dictionary.enabled = false;
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let frame = |reader: &mut Reader, lib: &mut Library, wait: f64, events: Vec<Event>| {
        time.set(time.get() + wait);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        })
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let copy = |reader: &mut Reader, lib: &mut Library| {
        let commands = frame(reader, lib, 0.01, vec![Event::Copy])
            .platform_output
            .commands;
        commands.into_iter().find_map(|c| match c {
            OutputCommand::CopyText(text) => Some(text),
            _ => None,
        })
    };
    let page = frame(&mut reader, &mut lib, 0.01, vec![]);
    let find = |words: &str, skip: usize| {
        page.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) => {
                    let text = t.galley.text();
                    let n = text[..text.find(words)?].chars().count() + skip;
                    let row = &t.galley.rows[0];
                    let left = t.pos + row.pos.to_vec2() + vec2(2., row.size.y / 2.);
                    Some(left + vec2(row.x_offset(n), 0.))
                }
                _ => None,
            })
            .unwrap()
    };
    let middle = find("Row 4 rests", 7);
    let steps = [
        (middle, "rests"),
        (find("Row 4 rests here", 11), "rests"),
        (find("Row 4 rests here", 13), "rests here"),
        (find("Row 4 rests here", 16), "rests here."),
        (find("Row 4 ends", 7), "rests here. Row 4 ends"),
        (find("Row 5 opens", 1), "rests here. Row 4 ends.\nRow"),
        (
            find("Row 4 ends", 7) + vec2(150., 0.),
            "rests here. Row 4 ends.",
        ),
        (middle + vec2(9., 0.), "rests"),
        (find("Row 4 rests", 5), "rests"),
        (find("Row 4 opens", 7), "opens. Row 4 rests"),
        (
            find("Row 3 ends", 1),
            "Row 3 ends.\nRow 4 opens. Row 4 rests",
        ),
    ];
    for (count, (to, expected)) in steps.iter().enumerate() {
        frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(middle)]);
        for pressed in [true, false, true] {
            assert!(reader.bar.is_none());
            frame(&mut reader, &mut lib, 0.1, vec![button(middle, pressed)]);
        }
        for (step, words) in &steps[..=count] {
            let moved = vec![Event::PointerMoved(*step)];
            frame(&mut reader, &mut lib, 0.1, moved);
            assert_eq!(copy(&mut reader, &mut lib).as_deref(), Some(*words));
            assert!(reader.bar.is_none());
        }
        frame(&mut reader, &mut lib, 0.1, vec![button(*to, false)]);
        assert!(reader.bar.is_some() && reader.think.is_none());
        let keep = [true, false].map(|pressed| Event::Key {
            key: Key::H,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        frame(&mut reader, &mut lib, 0.1, keep.to_vec());
        assert_eq!(lib.books[0].passages.len(), 1);
        assert_eq!(lib.books[0].passages[0].words, *expected);
        lib.update(id, Change::Passages(vec![])).unwrap();
    }
    let single = Some("rests");
    for (wait, shift, expected) in [
        (0.05, 0., single),
        (0.45, 0., single),
        (0.45, 6., single),
        (0.6, 0., None),
        (0.1, 12., None),
    ] {
        reader.think = None;
        frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(middle)]);
        frame(&mut reader, &mut lib, 0.01, vec![button(middle, true)]);
        frame(&mut reader, &mut lib, 0.01, vec![button(middle, false)]);
        let at = middle + vec2(shift, 0.);
        frame(
            &mut reader,
            &mut lib,
            wait - 0.01,
            [Event::PointerMoved(at), button(at, true)][usize::from(expected.is_none())..].to_vec(),
        );
        frame(&mut reader, &mut lib, 0.01, vec![button(at, false)]);
        assert_eq!(reader.bar.is_some(), expected.is_some(), "{wait} {shift}");
        let copied = copy(&mut reader, &mut lib);
        assert_eq!(copied.as_deref(), expected, "{wait} {shift}");
    }
    frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(middle)]);
    for pressed in [true, false, true, false, true, false] {
        frame(&mut reader, &mut lib, 0.05, vec![button(middle, pressed)]);
    }
    assert_eq!(copy(&mut reader, &mut lib).as_deref(), single);
    let quick = [true, false, true, false].map(|pressed| button(middle, pressed));
    frame(&mut reader, &mut lib, 1., quick.to_vec());
    assert_eq!(copy(&mut reader, &mut lib).as_deref(), single);
    let near = middle + vec2(60., 0.);
    frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(middle)]);
    frame(&mut reader, &mut lib, 0.01, vec![button(middle, true)]);
    frame(&mut reader, &mut lib, 0.01, vec![Event::PointerMoved(near)]);
    frame(
        &mut reader,
        &mut lib,
        0.01,
        vec![Event::PointerMoved(middle), button(middle, false)],
    );
    frame(&mut reader, &mut lib, 0.01, vec![button(middle, true)]);
    frame(&mut reader, &mut lib, 0.01, vec![Event::PointerMoved(near)]);
    frame(&mut reader, &mut lib, 0.01, vec![button(near, false)]);
    let part = copy(&mut reader, &mut lib).unwrap();
    assert!(part.starts_with("ests") && "ests here.".starts_with(&part));
    let edge = find("Row 8 opens", 7);
    frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(edge)]);
    for pressed in [true, false, true] {
        frame(&mut reader, &mut lib, 0.05, vec![button(edge, pressed)]);
    }
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0., -3.),
        modifiers: Modifiers::NONE,
    };
    frame(&mut reader, &mut lib, 0.01, vec![wheel]);
    let began = Instant::now();
    loop {
        let views = frame(&mut reader, &mut lib, 0.005, vec![]).viewport_output;
        if views[&ViewportId::ROOT].repaint_delay > Duration::from_secs(1) {
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
    frame(&mut reader, &mut lib, 0.01, vec![button(edge, false)]);
    let part = copy(&mut reader, &mut lib).unwrap();
    assert!(part.starts_with("opens. Row 8 rests here. Row 8 ends.\nRow 9 opens"));
    let last = part
        .trim_end_matches('.')
        .rsplit([' ', '\n'])
        .next()
        .unwrap();
    let whole = ["Row", "opens", "rests", "here", "ends"].contains(&last);
    assert!(whole || last.parse::<u8>().is_ok(), "{part}");
}

#[test]
fn selecting_beside_a_short_line_stays_in_its_paragraph() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let long = "A long line of quiet words runs beside the river and the old wall";
    let body = format!("<p>{long}.</p><p>Short one.</p><p>{long} again.</p>");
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
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut time = 0.;
    let mut frame = |events: Vec<Event>| {
        time += 0.6;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            time: Some(time),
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
    let page = frame(vec![]);
    let areas: Vec<Rect> = ["Chapter One", "Short one."]
        .iter()
        .map(|words| {
            page.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == *words => {
                        Some(t.galley.rect.translate(t.pos.to_vec2()))
                    }
                    _ => None,
                })
                .unwrap()
        })
        .collect();
    for (area, side, expected) in [
        (areas[1], 40., "one."),
        (areas[1], 200., "one."),
        (areas[1], 500., "one."),
        (areas[0], 150., "One"),
        (areas[0], -150., "Chapter "),
    ] {
        for y in [area.top() + 5., area.center().y, area.bottom() - 5.] {
            let text = if area == areas[0] {
                "Chapter "
            } else {
                "Short "
            };
            let row = page.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with(text) => {
                    let row = &t.galley.rows[0];
                    Some(t.pos.x + row.pos.x + row.x_offset(text.len()))
                }
                _ => None,
            });
            let from = pos2(row.unwrap(), area.center().y);
            let to = pos2(if side > 0. { area.right() } else { area.left() } + side, y);
            for event in [
                Event::PointerMoved(from),
                Event::PointerButton {
                    pos: from,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerMoved(to),
                Event::PointerButton {
                    pos: to,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ] {
                frame(vec![event]);
            }
            let copied = frame(vec![Event::Copy]).platform_output.commands;
            assert!(
                matches!(&copied[..], [OutputCommand::CopyText(s)] if s == expected),
                "{side} {y}: {copied:?}"
            );
        }
    }
}

#[test]
fn quick_clicks_in_two_places_are_not_a_double_click() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let line = |n: usize| format!("Row {n:02} garden river water light.");
    let body: String = (0..12).map(|n| format!("<p>{}</p>", line(n))).collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let long = line(0).len() + 1;
    let start = 12 + long * 4;
    let passage = Passage {
        start,
        stop: start + long - 1,
        words: line(4),
        thoughts: vec![],
        kept: 1,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage])).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut time = 0.;
    let mut frame = |reader: &mut Reader, wait: f64, events: Vec<Event>| {
        time += wait;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 900.))),
            time: Some(time),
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
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let page = frame(&mut reader, 0.01, vec![]);
    let [kept, plain, other] = [4, 8, 10].map(|n| {
        page.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == line(n) => {
                    let row = &t.galley.rows[0];
                    let left = t.pos + row.pos.to_vec2() + vec2(0., row.size.y / 2.);
                    let middle = (row.x_offset(9) + row.x_offset(10)) / 2.;
                    Some(left + vec2(middle - 2.5, 0.))
                }
                _ => None,
            })
            .unwrap()
    });
    for (spot, shift, expected) in [(kept, 0., Some(start)), (other, 5., None)] {
        frame(&mut reader, 1., vec![Event::PointerMoved(plain)]);
        for pressed in [true, false] {
            frame(&mut reader, 0.05, vec![button(plain, pressed)]);
        }
        let end = spot + vec2(shift, 0.);
        for (at, pressed) in [(spot, true), (end, false)] {
            let events = vec![Event::PointerMoved(at), button(at, pressed)];
            frame(&mut reader, 0.05, events);
        }
        assert_eq!(reader.think.take(), expected);
        assert!(reader.bar.is_none());
    }
}

#[test]
fn a_double_click_on_the_card_leaves_the_page_alone() {
    use crate::library::Passage;
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let line = |n: usize| format!("Garden {n:02} grows slowly beside the wall and the well.");
    let body: String = (0..60).map(|n| format!("<p>{}</p>", line(n))).collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let long = line(0).chars().count() + 1;
    let start = 12 + long;
    let passage = Passage {
        start,
        stop: start + long - 1,
        words: line(1),
        thoughts: vec![],
        kept: 0,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![passage])).unwrap();
    let reader = Reader::open(&mut lib, id).unwrap();
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    app.reader = Some(reader);
    app.launch = Entrance::DURATION;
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
    let time = std::cell::Cell::new(0.);
    let mut run = |app: &mut App, events: Vec<Event>| {
        std::thread::sleep(Duration::from_millis(4));
        time.set(time.get() + 0.01);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.update(ctx, &mut frame));
        let labels: HashMap<_, _> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => {
                    let place = t.visual_bounding_rect().center();
                    Some((t.galley.text().to_owned(), place))
                }
                _ => None,
            })
            .collect();
        let copied = out.platform_output.commands.iter().find_map(|c| match c {
            OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        });
        (labels, copied)
    };
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let hour = Duration::from_secs(3600);
    for _ in 0..3 {
        run(&mut app, vec![]);
    }
    app.reader.as_mut().unwrap().opened -= Duration::from_secs(1);
    let mut agree = Pos2::ZERO;
    for (name, frozen, shift) in [
        ("Done", false, None),
        ("Done", true, None),
        ("OK", false, None),
        ("OK", false, Some(-32.)),
        ("OK", true, Some(96.)),
        ("Remove Passage", false, None),
    ] {
        time.set(time.get() + 1.);
        if let Some(shift) = shift {
            let spot = agree + vec2(0., shift);
            run(&mut app, vec![Event::PointerMoved(spot)]);
            for pressed in [true, false, true, false] {
                run(&mut app, vec![press(spot, pressed)]);
            }
            let bar = app.reader.as_ref().unwrap().bar.unwrap();
            assert_eq!(bar.contains(agree), shift < 0., "{bar} {agree}");
        }
        let bar = app.reader.as_ref().unwrap().bar;
        if name == "OK" {
            app.error = "Something went wrong".into();
        } else {
            app.reader.as_mut().unwrap().think = Some(start);
        }
        for _ in 0..4 {
            run(&mut app, vec![]);
        }
        time.set(time.get() + 1.);
        let at = run(&mut app, vec![]).0[name];
        run(&mut app, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            assert!(app.note.is_some() || !app.error.is_empty());
            run(&mut app, vec![press(at, pressed)]);
        }
        assert!(app.note.is_none() && app.error.is_empty());
        if !frozen {
            run(&mut app, vec![]);
        }
        let closed = Instant::now();
        if let Some((_, since)) = &mut app.reader.as_mut().unwrap().shut {
            *since = if frozen {
                closed - Duration::from_secs(1)
            } else {
                closed + hour
            };
        }
        let near = at + vec2(5., 0.);
        for (spot, pressed) in [(near, true), (at, false)] {
            let events = vec![Event::PointerMoved(spot), press(spot, pressed)];
            run(&mut app, events);
        }
        assert!(app.note.is_none() && app.error.is_empty());
        assert_eq!(app.reader.as_ref().unwrap().bar, bar, "{name} {frozen}");
        let copied = run(&mut app, vec![Event::Copy]).1;
        assert_eq!(copied.is_some(), bar.is_some(), "{copied:?}");
        let (area, since) = app.reader.as_mut().unwrap().shut.as_mut().unwrap();
        assert!(area.contains(at) && *since >= closed, "{name} {frozen}");
        *since = Instant::now() - Duration::from_millis(500);
        time.set(time.get() + 1.);
        for pressed in [true, false, true, false] {
            run(&mut app, vec![press(near, pressed)]);
        }
        let copied = run(&mut app, vec![Event::Copy]).1.unwrap();
        assert!(line(0).contains(&copied) && !copied.contains([' ', '.']));
        time.set(time.get() + 1.);
        for pressed in [true, false] {
            run(&mut app, vec![press(near, pressed)]);
        }
        agree = at;
    }
    app.reader = Reader::new(app.lib.as_ref().unwrap(), id, Some(12 + long * 40)).ok();
    for _ in 0..3 {
        run(&mut app, vec![]);
    }
    app.reader.as_mut().unwrap().opened -= Duration::from_secs(1);
    time.set(time.get() + 1.);
    let place = |labels: HashMap<String, Pos2>| {
        let mut labels = labels.into_iter();
        labels.find(|l| l.0.starts_with("Back to ")).map(|l| l.1)
    };
    let back = place(run(&mut app, vec![]).0).unwrap();
    run(&mut app, vec![Event::PointerMoved(back)]);
    let area = Rect::from_center_size(back, Vec2::splat(16.));
    app.reader.as_mut().unwrap().shut = Some((area, Instant::now() + hour));
    for pressed in [true, false] {
        run(&mut app, vec![press(back, pressed)]);
    }
    let shut = &mut app.reader.as_mut().unwrap().shut;
    assert_eq!(shut.take().unwrap().0, area);
    for _ in 0..2 {
        for pressed in [true, false] {
            run(&mut app, vec![press(back, pressed)]);
        }
        app.reader.as_mut().unwrap().shut.as_mut().unwrap().1 = Instant::now() + hour;
    }
    assert_eq!(run(&mut app, vec![Event::Copy]).1, None);
    let began = Instant::now();
    while place(run(&mut app, vec![]).0).is_some() {
        assert!(began.elapsed() < Duration::from_secs(30));
    }
    assert!(app.reader.as_ref().unwrap().bar.is_none());
}

#[test]
fn stopped_line_stays_with_its_book() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let other = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    for title in ["Other", "Quiet Garden"] {
        fs::write(&path, STORY.replace("Quiet Garden", title)).unwrap();
        lib.import(&path).unwrap();
    }
    let id = lib.books[0].id;
    let files = [
        root.path().join("library.db"),
        lib.books[0].dir.join("metadata.db"),
        lib.books[1].dir.join("metadata.db"),
    ];
    let rows = |file: &PathBuf| -> Option<Vec<Option<usize>>> {
        let db = Connection::open(file).unwrap();
        let mut query = db.prepare("SELECT place FROM ribbons").ok()?;
        let rows = query.query_map([], |r| r.get(0)).unwrap();
        Some(rows.map(Result::unwrap).collect())
    };
    let place = |file: &PathBuf| {
        let books = "SELECT group_concat(title||anchor||' '||shift||' '||coalesce(progress,'')||' '||opened) FROM books";
        Connection::open(file)
            .unwrap()
            .query_row(books, [], |r| r.get::<_, String>(0))
            .unwrap()
    };
    lib.update(id, Change::Open).unwrap();
    lib.update(id, Change::Position(12, -4.5, 0.35)).unwrap();
    lib.update(id, Change::Passages(vec![])).unwrap();
    assert_eq!(files.each_ref().map(rows), [None, None, None]);
    let before = files.each_ref().map(place);
    let version = lib.version;
    for spot in [Some(20), Some(14), None, Some(3), Some(17)] {
        lib.update(id, Change::Ribbon(spot)).unwrap();
        assert_eq!([lib.books[0].ribbon, lib.books[1].ribbon], [spot, None]);
        let saved = Some(vec![spot]);
        assert_eq!(files.each_ref().map(rows), [saved.clone(), saved, None]);
    }
    assert_eq!(files.each_ref().map(place), before);
    assert_eq!(lib.version, version);
    lib.update(id, Change::Position(15, 0., 0.5)).unwrap();
    lib.update(id, Change::Rename("Quiet Yard")).unwrap();
    assert_eq!(lib.import(&path).unwrap(), id);
    assert_eq!(lib.books[0].ribbon, Some(17));
    drop(lib);
    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!([lib.books[0].ribbon, lib.books[1].ribbon], [Some(17), None]);
    let mut copy = Library::open(home.path(), other.path(), Some(&lib), false).unwrap();
    assert_eq!(
        [copy.books[0].ribbon, copy.books[1].ribbon],
        [Some(17), None]
    );
    copy.update(copy.books[0].id, Change::Ribbon(Some(9)))
        .unwrap();
    let kept = [
        other.path().join("library.db"),
        copy.books[0].dir.join("metadata.db"),
    ];
    drop(copy);
    for file in &kept {
        for drop_table in [false, true] {
            if drop_table {
                let db = Connection::open(file).unwrap();
                db.execute_batch("DROP TABLE ribbons").unwrap();
            } else {
                fs::remove_file(file).unwrap();
            }
            let copy = Library::open(home.path(), other.path(), None, true).unwrap();
            assert_eq!(copy.books[0].ribbon, Some(9), "{drop_table} {file:?}");
            drop(copy);
            let saved = Some(vec![Some(9)]);
            assert_eq!(kept.each_ref().map(rows), [saved.clone(), saved]);
        }
    }
    let mut copy = Library::open(home.path(), other.path(), None, true).unwrap();
    copy.remove(copy.books[0].id).unwrap();
    assert_eq!(rows(&kept[0]), Some(vec![]));
    assert_eq!(rows(&files[0]), Some(vec![Some(17)]));
}

#[test]
fn newest_stopped_line_wins_when_the_files_differ() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let files = [
        root.path().join("library.db"),
        lib.books[0].dir.join("metadata.db"),
    ];
    type Saved = (Option<usize>, f64);
    let rows = |file: &PathBuf| -> Vec<Saved> {
        let db = Connection::open(file).unwrap();
        let mut query = db.prepare("SELECT place,laid FROM ribbons").unwrap();
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)));
        rows.unwrap().map(Result::unwrap).collect()
    };
    let mut stages: Vec<(Saved, [Vec<u8>; 2])> = vec![];
    for (n, spot) in [Some(5), Some(14), None, Some(8)].into_iter().enumerate() {
        lib.update(id, Change::Ribbon(spot)).unwrap();
        drop(lib);
        if n == 0 {
            for file in &files {
                Connection::open(file)
                    .unwrap()
                    .execute("UPDATE ribbons SET laid=laid+86400", [])
                    .unwrap();
            }
        }
        let saved = rows(&files[0]);
        assert!(saved == rows(&files[1]) && saved.len() == 1 && saved[0].0 == spot);
        assert!(stages.last().is_none_or(|last| last.0.1 < saved[0].1));
        let bytes = files.each_ref().map(|file| fs::read(file).unwrap());
        stages.push((saved[0], bytes));
        lib = Library::open(home.path(), root.path(), None, true).unwrap();
    }
    drop(lib);
    for newer in 1..stages.len() {
        for older in 0..newer {
            for n in [0, 1] {
                let (saved, latest) = &stages[newer];
                for (file, bytes) in files.iter().zip(latest) {
                    fs::write(file, bytes).unwrap();
                }
                fs::write(&files[n], &stages[older].1[n]).unwrap();
                for lost in [None, Some(0), Some(1)] {
                    if let Some(k) = lost {
                        fs::remove_file(&files[k]).unwrap();
                    }
                    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
                    let case = format!("{older} {newer} {n} {lost:?}");
                    assert_eq!(lib.books[0].ribbon, saved.0, "{case}");
                    drop(lib);
                    for file in &files {
                        assert_eq!(rows(file), [*saved], "{case} {file:?}");
                    }
                }
            }
        }
    }
    let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
    lib.update(id, Change::Position(3, 0., 0.1)).unwrap();
    let older = fs::read(&files[0]).unwrap();
    lib.update(id, Change::Position(20, 0., 0.9)).unwrap();
    lib.update(id, Change::Ribbon(Some(21))).unwrap();
    drop(lib);
    fs::write(&files[0], older).unwrap();
    let lib = Library::open(home.path(), root.path(), None, true).unwrap();
    assert_eq!(lib.books[0].ribbon, Some(21));
    let place = |file: &PathBuf| {
        let db = Connection::open(file).unwrap();
        let place = db.query_row("SELECT anchor FROM books", [], |r| r.get::<_, i64>(0));
        place.unwrap()
    };
    assert_eq!(files.each_ref().map(place), [3, 20]);
    assert_eq!(rows(&files[0]), rows(&files[1]));
}

#[test]
fn a_damaged_mark_never_costs_the_library() {
    for (saved, fill) in [(true, 0), (false, 0), (true, 0xa5), (false, 0xa5)] {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        for n in 0..3 {
            fs::write(&path, STORY.replace("Quiet Garden", &format!("Book {n}"))).unwrap();
            let id = lib.import(&path).unwrap();
            lib.update(id, Change::Ribbon(Some(12 + n))).unwrap();
        }
        lib.db
            .execute("REPLACE INTO state VALUES('hover_lookup','0')", [])
            .unwrap();
        let root_page = "SELECT rootpage FROM sqlite_schema WHERE name='ribbons'";
        let page: usize = lib.db.query_row(root_page, [], |r| r.get(0)).unwrap();
        let mut expected: Vec<_> = lib.books.iter().map(|b| (b.id, b.ribbon)).collect();
        fs::remove_file(lib.books[0].dir.join("metadata.db")).unwrap();
        expected[0].1 = None;
        drop(lib);
        let index = root.path().join("library.db");
        let mut bytes = fs::read(&index).unwrap();
        bytes[(page - 1) * 4096..page * 4096].fill(fill);
        fs::write(&index, bytes).unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, saved).unwrap();
        assert!(lib.recovered.is_none(), "{saved} {fill}");
        let found: Vec<_> = lib.books.iter().map(|b| (b.id, b.ribbon)).collect();
        assert_eq!(found, expected, "{saved} {fill}");
        let hover = "SELECT value FROM state WHERE key='hover_lookup'";
        let hover: String = lib.db.query_row(hover, [], |r| r.get(0)).unwrap();
        assert_eq!(hover, "0");
        lib.update(found[0].0, Change::Ribbon(Some(9))).unwrap();
        lib.remove(found[1].0).unwrap();
        drop(lib);
        let lib = Library::open(home.path(), root.path(), None, true).unwrap();
        let marks: Vec<_> = lib.books.iter().map(|b| b.ribbon).collect();
        assert_eq!(marks, [Some(9), expected[2].1]);
        let check: String = lib
            .db
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(check, "ok");
    }
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let index = root.path().join("library.db");
    let other = Connection::open(&index).unwrap();
    other
        .execute_batch("CREATE TABLE ribbons(laid REAL); INSERT INTO ribbons VALUES(1.5);")
        .unwrap();
    drop(other);
    let mut bytes = fs::read(&index).unwrap();
    bytes[4096..8192].fill(0xa5);
    fs::write(&index, &bytes).unwrap();
    fs::write(root.path().join("notes.txt"), "Mine").unwrap();
    assert!(Library::open(home.path(), root.path(), None, false).is_err());
    assert_eq!(fs::read(&index).unwrap(), bytes);
}

#[test]
fn stopped_line_saves_in_both_files_or_in_neither() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let files = [
        root.path().join("library.db"),
        lib.books[0].dir.join("metadata.db"),
    ];
    let digest = lib.books[0].digest.clone();
    let rows = |file: &PathBuf| -> Option<Vec<Option<usize>>> {
        let db = Connection::open(file).unwrap();
        let mut query = db.prepare("SELECT place FROM ribbons").ok()?;
        let rows = query.query_map([], |r| r.get(0)).unwrap();
        Some(rows.map(Result::unwrap).collect())
    };
    let label = |name: &str| {
        Connection::open(&files[1])
            .unwrap()
            .execute("UPDATE books SET digest=?", [name])
            .unwrap();
    };
    let mut last = None;
    for spot in [Some(6), Some(18), None] {
        label("other");
        assert!(lib.update(id, Change::Ribbon(spot)).is_err());
        assert_eq!(lib.books[0].ribbon, last);
        let saved = last.map(|_| vec![last]);
        assert_eq!(files.each_ref().map(rows), [saved.clone(), saved]);
        label(&digest);
        lib.update(id, Change::Ribbon(spot)).unwrap();
        assert_eq!(lib.books[0].ribbon, spot);
        let saved = Some(vec![spot]);
        assert_eq!(files.each_ref().map(rows), [saved.clone(), saved]);
        last = spot;
    }
}

#[test]
fn damaged_files_never_lose_the_stopped_line_or_the_library() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let mut expected = HashMap::new();
    for n in 0..2 {
        fs::write(&path, STORY.replace("Quiet Garden", &format!("Book {n}"))).unwrap();
        let id = lib.import(&path).unwrap();
        lib.update(id, Change::Ribbon(Some(12 + n))).unwrap();
        expected.insert(lib.books[0].digest.clone(), Some(12 + n));
    }
    let id = lib.books[0].id;
    let digest = lib.books[0].digest.clone();
    let meta = lib.books[0].dir.join("metadata.db");
    drop(lib);
    let files = [root.path().join("library.db"), meta];
    let good = files.each_ref().map(|file| fs::read(file).unwrap());
    let mut rebuilt = [0; 2];
    let mut refused = 0;
    for (n, file) in files.iter().enumerate() {
        for page in 0..good[n].len() / 4096 {
            for fill in [0, 0xa5] {
                let mut bad = good[n].clone();
                bad[page * 4096..(page + 1) * 4096].fill(fill);
                fs::write(file, &bad).unwrap();
                let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
                assert_eq!(lib.books.len(), 2);
                for book in &lib.books {
                    let spot = expected[&book.digest];
                    assert_eq!(book.ribbon, spot, "{page} {fill} {file:?}");
                }
                if let Some(damaged) = &lib.recovered {
                    fs::remove_file(damaged).unwrap();
                }
                let id = lib.books.iter().find(|b| b.digest == digest).unwrap().id;
                let rows = |file: &PathBuf| {
                    let query = "SELECT place FROM ribbons ORDER BY place=?1 DESC LIMIT 1";
                    let db = Connection::open(file).unwrap();
                    db.query_row(query, [13], |r| r.get::<_, Option<usize>>(0))
                };
                let moved = lib.update(id, Change::Position(3, 0., 0.1)).is_ok();
                if moved {
                    for file in &files {
                        assert_eq!(rows(file).unwrap(), Some(13), "{page} {fill} {file:?}");
                    }
                }
                let marked = lib.update(id, Change::Ribbon(Some(9))).is_ok();
                assert_eq!(marked, moved, "{page} {fill} {file:?}");
                let spot = lib.books.iter().find(|b| b.id == id).unwrap().ribbon;
                assert_eq!(spot, Some(if marked { 9 } else { 13 }));
                drop(lib);
                refused += usize::from(!moved);
                rebuilt[n] += usize::from(fs::read(file).unwrap() != bad);
                for (file, bytes) in files.iter().zip(&good) {
                    fs::write(file, bytes).unwrap();
                }
            }
        }
    }
    assert!(rebuilt.iter().all(|n| *n > 4), "{rebuilt:?}");
    assert!(refused < 4, "{refused}");
    for damage in [
        "place='x'",
        "place=-1",
        "place=1.5",
        "place=x'ff'",
        "laid='x'",
        "laid=x'ff'",
        "laid=9e999",
    ] {
        for hurt in [0..1, 1..2, 0..2] {
            for file in &files[hurt.clone()] {
                Connection::open(file)
                    .unwrap()
                    .execute(&format!("UPDATE ribbons SET {damage}"), [])
                    .unwrap();
            }
            let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
            assert_eq!(lib.books.len(), 2);
            let spot = lib.books.iter().find(|b| b.id == id).unwrap().ribbon;
            let lost = hurt.len() == 2 && damage != "laid=9e999";
            assert_eq!(spot, (!lost).then_some(13), "{damage} {hurt:?}");
            lib.update(id, Change::Ribbon(Some(7))).unwrap();
            drop(lib);
            let lib = Library::open(home.path(), root.path(), None, true).unwrap();
            let spot = lib.books.iter().find(|b| b.id == id).unwrap().ribbon;
            assert_eq!(spot, Some(7), "{damage} {hurt:?}");
            drop(lib);
            for (file, bytes) in files.iter().zip(&good) {
                fs::write(file, bytes).unwrap();
            }
        }
    }
}

#[test]
fn a_double_or_right_click_marks_the_line_where_reading_stopped() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let paragraph = |n: usize| {
        format!(
            "Row {n} holds a quiet garden beside the river, and the long road home bends twice before the water, then it wraps onto a second line with pears."
        )
    };
    let body: String = (0..60)
        .map(|n| format!("<p>{}</p>", paragraph(n)))
        .collect();
    let plain = (0..60).fold("Chapter One\n".to_owned(), |text, n| {
        text + &paragraph(n) + "\n"
    });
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
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let frame = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        time.set(time.get() + 0.02);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        })
    };
    let press = |pos, button, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let spot = |out: &FullOutput, n: usize, words: &str| {
        let text = paragraph(n);
        let first = plain.find(&text).unwrap();
        let at = text.find(words).unwrap() + words.len() / 2;
        let found = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == text => {
                let mut index = 0;
                t.galley.rows.iter().find_map(|row| {
                    let begun = index;
                    index += row.glyphs.len();
                    let left = t.pos + row.pos.to_vec2();
                    (begun..index).contains(&at).then(|| {
                        let middle = vec2(row.x_offset(at - begun), row.size.y / 2.);
                        (left + middle, first + begun..first + index)
                    })
                })
            }
            _ => None,
        });
        found.unwrap()
    };
    let bands = |out: &FullOutput| {
        let mut areas = [Rect::NOTHING; 2];
        for s in &out.shapes {
            if let Shape::Mesh(mesh) = &s.shape {
                for v in &mesh.vertices {
                    areas[0].extend_with(v.pos);
                    if v.color.a() == 255 {
                        areas[1].extend_with(v.pos);
                    }
                }
            }
        }
        areas
    };
    let label = |out: &FullOutput, name: &str| {
        out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == name => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
    };
    let place = |lib: &Library| {
        let books = "SELECT anchor||' '||shift||' '||coalesce(progress,'') FROM books";
        let place = lib.db.query_row(books, [], |r| r.get::<_, String>(0));
        place.unwrap()
    };
    let page = frame(&mut reader, &mut lib, vec![]);
    let start = place(&lib);
    assert!(!bands(&page)[0].is_positive());
    let mut lines = vec![];
    for (n, words, right, by_key) in [
        (2, "garden", false, true),
        (3, "second", true, false),
        (1, "water", false, false),
        (3, "home", true, true),
        (2, "pears", true, true),
        (2, "river", true, true),
    ] {
        let case = format!("{n} {words}");
        let (at, line) = spot(&page, n, words);
        time.set(time.get() + 1.);
        reader.shut = None;
        frame(&mut reader, &mut lib, vec![Event::PointerMoved(at)]);
        let clicks = if right {
            vec![(PointerButton::Secondary, true)]
        } else {
            [true, false, true, false]
                .map(|pressed| (PointerButton::Primary, pressed))
                .to_vec()
        };
        for (button, pressed) in clicks {
            frame(&mut reader, &mut lib, vec![press(at, button, pressed)]);
        }
        let shown = frame(&mut reader, &mut lib, vec![]);
        assert!(reader.bar.is_some_and(|bar| !bar.contains(at)), "{case}");
        assert!(label(&shown, "Remove Mark").is_none(), "{case}");
        let mark = label(&shown, "I Stopped Here").unwrap();
        if right {
            let events = vec![press(at, PointerButton::Secondary, false)];
            frame(&mut reader, &mut lib, events);
            assert!(reader.bar.is_some(), "{case}");
        }
        if by_key {
            for (pressed, repeat) in [(true, false), (true, true), (false, false)] {
                let key = Event::Key {
                    key: Key::S,
                    physical_key: None,
                    pressed,
                    repeat,
                    modifiers: Modifiers::NONE,
                };
                frame(&mut reader, &mut lib, vec![key]);
            }
        } else {
            frame(&mut reader, &mut lib, vec![Event::PointerMoved(mark)]);
            for pressed in [true, false] {
                let click = press(mark, PointerButton::Primary, pressed);
                frame(&mut reader, &mut lib, vec![click]);
            }
        }
        let shown = frame(&mut reader, &mut lib, vec![]);
        assert!(reader.bar.is_none() && reader.think.is_none(), "{case}");
        assert!(reader.fault.is_none() && lib.books[0].passages.is_empty());
        let saved = lib.books[0].ribbon.unwrap();
        assert!(line.contains(&saved), "{case} {saved} {line:?}");
        assert!(plain[saved..].starts_with(|c: char| c.is_alphabetic()));
        let [band, edge] = bands(&shown);
        for area in [band, edge] {
            assert!((area.center().y - at.y).abs() < 1.2, "{case} {area:?} {at}");
            assert!((34.0..38.4).contains(&area.height()), "{case} {area:?}");
        }
        assert!((edge.left() - 23.).abs() < 1. && (3.0..4.1).contains(&edge.width()));
        assert!((band.right() - 877.).abs() < 1. && band.left() == edge.left());
        assert_eq!(spot(&shown, n, words).0, at, "{case}");
        let copied = frame(&mut reader, &mut lib, vec![Event::Copy]);
        assert!(copied.platform_output.commands.is_empty(), "{case}");
        lines.push(line);
    }
    assert_ne!(lines[4], lines[5]);
    for ends in [[(1, "garden"), (2, "pears")], [(3, "pears"), (1, "quiet")]] {
        let [(from, _), (to, line)] = ends.map(|(n, words)| spot(&page, n, words));
        time.set(time.get() + 1.);
        reader.shut = None;
        for events in [
            vec![Event::PointerMoved(from)],
            vec![press(from, PointerButton::Primary, true)],
            vec![Event::PointerMoved(to)],
            vec![press(to, PointerButton::Primary, false)],
        ] {
            frame(&mut reader, &mut lib, events);
        }
        let keys = [true, false].map(|pressed| Event::Key {
            key: Key::S,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        let shown = frame(&mut reader, &mut lib, keys.to_vec());
        assert!(line.contains(&lib.books[0].ribbon.unwrap()), "{ends:?}");
        let shown = [shown, frame(&mut reader, &mut lib, vec![])];
        assert!((bands(&shown[1])[1].center().y - to.y).abs() < 1.2);
    }
    let (at, _) = spot(&page, 1, "river");
    for (label_shown, ribbon) in [("Remove Mark", None), ("I Stopped Here", Some(()))] {
        time.set(time.get() + 1.);
        reader.shut = None;
        let right = press(at, PointerButton::Secondary, true);
        frame(&mut reader, &mut lib, vec![Event::PointerMoved(at), right]);
        let shown = frame(&mut reader, &mut lib, vec![]);
        let mark = label(&shown, label_shown).unwrap();
        frame(&mut reader, &mut lib, vec![Event::PointerMoved(mark)]);
        for pressed in [true, false] {
            let click = press(mark, PointerButton::Primary, pressed);
            frame(&mut reader, &mut lib, vec![click]);
        }
        let shown = frame(&mut reader, &mut lib, vec![]);
        assert_eq!(lib.books[0].ribbon.map(|_| ()), ribbon);
        assert_eq!(bands(&shown)[0].is_positive(), ribbon.is_some());
    }
    assert_eq!(place(&lib), start);
    drop(lib);
    let mut lib = Library::open(home.path(), root.path(), None, true).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let shown = frame(&mut reader, &mut lib, vec![]);
    assert!((bands(&shown)[1].center().y - at.y).abs() < 1.2);
}

#[test]
fn a_stray_key_never_moves_the_mark_out_of_sight() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let paragraph = |n: usize| format!("Row {n} rests beside the quiet river.");
    let body: String = (0..90)
        .map(|n| format!("<p>{}</p>", paragraph(n)))
        .collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    reader.dictionary.enabled = false;
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let frame = |reader: &mut Reader, lib: &mut Library, events| {
        time.set(time.get() + 0.02);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        })
    };
    let tap = |reader: &mut Reader, lib: &mut Library, key| {
        for pressed in [true, false] {
            let key = Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            frame(reader, lib, vec![key]);
        }
        let began = Instant::now();
        loop {
            let out = frame(reader, lib, vec![]);
            if out.viewport_output[&ViewportId::ROOT].repaint_delay > Duration::from_secs(1) {
                break out;
            }
            std::thread::sleep(Duration::from_millis(4));
            assert!(began.elapsed() < Duration::from_secs(30));
        }
    };
    let first = |n: usize| 12 + (0..n).map(|k| paragraph(k).len() + 1).sum::<usize>();
    let page = tap(&mut reader, &mut lib, Key::Home);
    let spot = |n: usize| {
        let found = page.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == paragraph(n) => {
                let row = &t.galley.rows[0];
                Some(t.pos + row.pos.to_vec2() + vec2(row.x_offset(9) + 3., row.size.y / 2.))
            }
            _ => None,
        });
        found.unwrap()
    };
    let select = |reader: &mut Reader, lib: &mut Library, pos| {
        reader.shut = None;
        time.set(time.get() + 1.);
        frame(reader, lib, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let click = Event::PointerButton {
                pos,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(reader, lib, vec![click]);
        }
        assert!(reader.bar.is_some());
    };
    select(&mut reader, &mut lib, spot(2));
    tap(&mut reader, &mut lib, Key::S);
    let old = lib.books[0].ribbon;
    assert!((first(2)..first(3)).contains(&old.unwrap()));
    select(&mut reader, &mut lib, spot(5));
    for away in [Key::PageDown, Key::End] {
        tap(&mut reader, &mut lib, away);
        assert!(reader.bar.is_none());
        tap(&mut reader, &mut lib, Key::S);
        assert_eq!(lib.books[0].ribbon, old, "{away:?}");
    }
    tap(&mut reader, &mut lib, Key::Home);
    assert!(reader.bar.is_none());
    tap(&mut reader, &mut lib, Key::S);
    assert!((first(5)..first(6)).contains(&lib.books[0].ribbon.unwrap()));
}

#[test]
fn every_selected_word_can_be_marked_at_any_page_offset() {
    let paragraph = |n: usize| {
        format!(
            "Row {n} rests beside the quiet river and turns home before the rain begins to fall on it."
        )
    };
    let body: String = (0..40)
        .map(|n| format!("<p>{}</p>", paragraph(n)))
        .collect();
    let check = |ratio: f32| {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        fs::write(
            &path,
            STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
        )
        .unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
        let ctx = Context::default();
        let mut fonts = FontDefinitions::default();
        for name in [
            "Regular",
            "Italic",
            "Bold",
            "BoldItalic",
            "SemiBold",
            "Medium",
        ] {
            fonts.families.insert(
                FontFamily::Name(name.into()),
                fonts.families[&FontFamily::Proportional].clone(),
            );
        }
        ctx.set_fonts(fonts);
        let mut time = 0.;
        let mut missed = vec![];
        let start = 12 + (0..9).map(|n| paragraph(n).len() + 1).sum::<usize>();
        for step in 0..50 {
            let shift = 28. + step as f32 * 0.13;
            lib.update(id, Change::Position(start, shift, 0.2)).unwrap();
            let mut reader = Reader::open(&mut lib, id).unwrap();
            reader.dictionary.enabled = false;
            for y in [1., 640.] {
                let pos = pos2(300., y);
                let click = |pressed| Event::PointerButton {
                    pos,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                let mut offered = false;
                for events in [
                    vec![],
                    vec![Event::PointerMoved(pos)],
                    vec![click(true)],
                    vec![click(false)],
                ] {
                    time += 0.6;
                    let mut input = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
                        time: Some(time),
                        focused: true,
                        events,
                        ..Default::default()
                    };
                    let root = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
                    root.native_pixels_per_point = Some(ratio);
                    let out = ctx.run(input, |ctx| {
                        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            reader
                                .show(ui, &mut lib, &mut Appearance::default(), true, false, false)
                                .unwrap();
                        });
                    });
                    offered = out.shapes.iter().any(
                        |s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "I Stopped Here"),
                    );
                }
                assert!(reader.bar.is_some(), "{ratio} {shift} {y}");
                if !offered {
                    missed.push(format!("{ratio} {shift} {y}"));
                }
            }
        }
        assert!(missed.is_empty(), "{missed:?}");
    };
    std::thread::scope(|threads| {
        for ratio in [1., 1.25, 1.5, 1.75] {
            let check = &check;
            threads.spawn(move || check(ratio));
        }
    });
}

#[test]
fn the_mark_lands_on_the_line_under_the_pointer() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let paragraph = |n: usize| {
        let text = if n.is_multiple_of(2) {
            "It was late, he said; the road (which bends) ended “there” - or here. Well? "
        } else {
            "园丁没有日历。她知道「季节」！他说：《花园》很好，她说「是的」。"
        };
        format!("Row {n} {}", text.repeat(5)).trim_end().to_owned()
    };
    let body: String = (0..6).map(|n| format!("<p>{}</p>", paragraph(n))).collect();
    let plain = (0..6).fold("Chapter One\n".to_owned(), |text, n| {
        text + &paragraph(n) + "\n"
    });
    let plain: Vec<char> = plain.chars().collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut time = 0.;
    let mut wrong = vec![];
    let mut ends = std::collections::HashSet::new();
    let mut gaps = 0;
    for width in [560., 610., 760., 900.] {
        let mut reader = Reader::open(&mut lib, id).unwrap();
        reader.dictionary.enabled = false;
        let mut frame = |reader: &mut Reader, lib: &mut Library, wait: f64, events| {
            time += wait;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 700.))),
                time: Some(time),
                focused: true,
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    reader
                        .show(ui, lib, &mut Appearance::default(), true, false, false)
                        .unwrap();
                });
            })
        };
        let page = frame(&mut reader, &mut lib, 0.02, vec![]);
        let mut rows = vec![];
        for s in &page.shapes {
            let Shape::Text(t) = &s.shape else {
                continue;
            };
            let text: Vec<char> = t.galley.text().chars().collect();
            let Some(mut index) = plain.windows(text.len()).position(|w| w == text) else {
                continue;
            };
            for row in &t.galley.rows {
                let area = Rect::from_min_size(t.pos + row.pos.to_vec2(), row.size);
                let count = row.glyphs.len();
                if count > 3 && area.top() > 60. && area.bottom() < s.clip_rect.bottom() + 1.5 {
                    let middle = |n: usize| {
                        let x = (row.x_offset(n) + row.x_offset(n + 1)) / 2.;
                        pos2(area.left() + x, area.center().y)
                    };
                    let last = area.left() + row.x_offset(count);
                    let mut spots = vec![
                        pos2(area.left() - 14., area.center().y),
                        middle(0),
                        middle(count - 1),
                        pos2(last + 14., area.center().y),
                    ];
                    let line: String = plain[index..index + count].iter().collect();
                    if let Some(gap) = line.find("” - ") {
                        spots.push(middle(line[..gap].chars().count() + 1));
                        gaps += 1;
                    }
                    rows.push((index..index + count, spots));
                    let tail: String = plain[index + count - 2..index + count].iter().collect();
                    ends.extend([format!("^{}", plain[index]), tail]);
                }
                index += count;
            }
        }
        assert!(rows.len() > 9, "{width}");
        for (n, (row, spots)) in rows.iter().enumerate() {
            for (k, at) in spots.iter().enumerate() {
                let (button, clicks) = if (n + k).is_multiple_of(3) {
                    (PointerButton::Primary, 2)
                } else {
                    (PointerButton::Secondary, 1)
                };
                reader.shut = None;
                lib.books[0].ribbon = None;
                frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(*at)]);
                for pressed in [true, false].repeat(clicks) {
                    let click = Event::PointerButton {
                        pos: *at,
                        button,
                        pressed,
                        modifiers: Modifiers::NONE,
                    };
                    frame(&mut reader, &mut lib, 0.02, vec![click]);
                }
                let keys = [true, false].map(|pressed| Event::Key {
                    key: Key::S,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
                frame(&mut reader, &mut lib, 0.02, keys.to_vec());
                let mark = lib.books[0].ribbon;
                if !mark.is_some_and(|mark| row.contains(&mark)) {
                    let text: String = plain[row.clone()].iter().collect();
                    wrong.push(format!("{width} {k} {button:?} {mark:?} {row:?} {text}"));
                }
            }
        }
    }
    for end in ["^，", "^：", ", ", ". ", "? ", "：《"] {
        assert!(ends.contains(end), "{end}");
    }
    assert!(gaps > 9);
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

#[test]
fn clicks_beside_a_line_take_its_nearest_word() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let said = "- Well, he said, “this is the end.”";
    let next = format!("{}Row two begins here.", "\u{a0}".repeat(9));
    let mut picture = Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(24, 24)
        .write_to(&mut picture, image::ImageFormat::Png)
        .unwrap();
    use base64::Engine as _;
    let picture = base64::engine::general_purpose::STANDARD.encode(picture.get_ref());
    let gate = "Wide \u{fffc}\u{2060} gate opens.";
    let body = format!(
        "<p>{said}</p><p>Row one ends here.</p><p>{next}</p><p>Wide <image l:href='#a'/> gate opens.</p>"
    );
    fs::write(
        &path,
        STORY
            .replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body)
            .replace(
                "</body>",
                &format!("</body><binary id='a'>{picture}</binary>"),
            ),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    reader.dictionary.enabled = false;
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut time = 0.;
    let mut frame = |reader: &mut Reader, lib: &mut Library, events| {
        time += 0.02;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        });
        let copied = out.platform_output.commands.iter().find_map(|c| match c {
            OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        });
        (out.shapes, copied)
    };
    let page = frame(&mut reader, &mut lib, vec![]).0;
    let spot = |text: &str, n: usize| {
        let found = page.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == text => {
                let row = &t.galley.rows[0];
                assert_eq!(t.galley.rows.len(), 1);
                let x = (row.x_offset(n) + row.x_offset(n + 1)) / 2.;
                Some(t.pos + row.pos.to_vec2() + vec2(x, row.size.y / 2.))
            }
            _ => None,
        });
        found.unwrap()
    };
    let press = |pos, button, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let [left, right] = [PointerButton::Primary, PointerButton::Secondary];
    let last = said.chars().count() - 1;
    for (at, expected) in [
        (spot(said, 0), "-"),
        (spot(said, 0) - vec2(20., 0.), "Well"),
        (spot(said, 1), "Well"),
        (spot(said, 16), "said"),
        (spot(said, last), "”"),
        (spot(said, last) + vec2(20., 0.), "end"),
        (spot(said, last) + vec2(400., 0.), "end"),
        (spot(gate, 5), "Wide"),
    ] {
        for (button, clicks) in [(left, 2), (right, 1)] {
            reader.shut = None;
            for _ in 0..30 {
                frame(&mut reader, &mut lib, vec![Event::PointerMoved(at)]);
            }
            for pressed in [true, false].repeat(clicks) {
                frame(&mut reader, &mut lib, vec![press(at, button, pressed)]);
            }
            assert!(reader.bar.is_some());
            let copied = frame(&mut reader, &mut lib, vec![Event::Copy]).1;
            assert_eq!(copied.as_deref(), Some(expected), "{button:?} {at}");
        }
    }
    let [from, to] = [spot("Row one ends here.", 5), spot(&next, 18)];
    reader.shut = None;
    for _ in 0..30 {
        frame(&mut reader, &mut lib, vec![Event::PointerMoved(from)]);
    }
    frame(&mut reader, &mut lib, vec![press(from, left, true)]);
    frame(&mut reader, &mut lib, vec![Event::PointerMoved(to)]);
    frame(&mut reader, &mut lib, vec![press(to, left, false)]);
    let copied = frame(&mut reader, &mut lib, vec![Event::Copy]).1;
    let start = 12 + said.chars().count() + 1 + 19;
    for (at, expected) in [
        (spot(&next, 4), start + 9),
        (spot(&next, 8), start + 9),
        (spot(&next, 12), start + 11),
        (spot("Row one ends here.", 7), start - 13),
    ] {
        lib.books[0].ribbon = None;
        frame(&mut reader, &mut lib, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            frame(&mut reader, &mut lib, vec![press(at, right, pressed)]);
        }
        let still = frame(&mut reader, &mut lib, vec![Event::Copy]).1;
        assert_eq!(still, copied);
        for pressed in [true, false] {
            let key = Event::Key {
                key: Key::S,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            frame(&mut reader, &mut lib, vec![key]);
        }
        assert_eq!(lib.books[0].ribbon, Some(expected), "{at}");
        reader.shut = None;
        for _ in 0..30 {
            frame(&mut reader, &mut lib, vec![Event::PointerMoved(from)]);
        }
        frame(&mut reader, &mut lib, vec![press(from, left, true)]);
        frame(&mut reader, &mut lib, vec![Event::PointerMoved(to)]);
        frame(&mut reader, &mut lib, vec![press(to, left, false)]);
    }
}

#[test]
fn only_lines_in_sight_are_selected_and_marked() {
    let long = |n: usize| {
        format!(
            "Line {n} follows the river past the old mill and the quiet garden, then turns back home before the evening rain, and nobody there minds it."
        )
    };
    let mut body = format!("<epigraph><p>{}</p></epigraph>", long(1));
    for n in 1..5 {
        let [plain, quote, text, last] = [0, 1, 2, 6].map(|k| long(n * 10 + k));
        let cell = [3, 4, 5].map(|k| long(n * 10 + k)).join(" ");
        body += &format!(
            "<p>{plain}</p><cite><p>{quote}</p></cite><poem><stanza><v>Verse {n} opens</v><v>Verse {n} ends</v></stanza></poem><subtitle>Part {n}</subtitle><p>{text}</p><table><tr><td>Cell {n}</td><td>{cell}</td></tr></table><p>{last}</p>"
        );
    }
    let body = &body;
    let check = move |size: Vec2, opening: &str| {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        fs::write(
            &path,
            STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", body),
        )
        .unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
        let ctx = Context::default();
        let mut fonts = FontDefinitions::default();
        for name in [
            "Regular",
            "Italic",
            "Bold",
            "BoldItalic",
            "SemiBold",
            "Medium",
        ] {
            fonts.families.insert(
                FontFamily::Name(name.into()),
                fonts.families[&FontFamily::Proportional].clone(),
            );
        }
        ctx.set_fonts(fonts);
        let mut time = 0.;
        let mut frame = |reader: &mut Reader, lib: &mut Library, wait: f64, events| {
            time += wait;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                time: Some(time),
                focused: true,
                events,
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    reader
                        .show(ui, lib, &mut Appearance::default(), true, false, false)
                        .unwrap();
                });
            });
            let copied = out.platform_output.commands.iter().find_map(|c| match c {
                OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            });
            let delay = out.viewport_output[&ViewportId::ROOT].repaint_delay;
            (out.shapes, copied, delay)
        };
        let key = |key, modifiers| {
            [true, false]
                .map(|pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                })
                .to_vec()
        };
        let press = |pos, button, pressed| {
            vec![Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            }]
        };
        let mut reader = Reader::open(&mut lib, id).unwrap();
        let all = key(Key::A, Modifiers::COMMAND);
        frame(&mut reader, &mut lib, 0.02, all);
        let plain = frame(&mut reader, &mut lib, 0.02, vec![Event::Copy]).1;
        let plain = plain.unwrap();
        assert!(plain.is_ascii());
        let start = plain.find(opening).unwrap();
        let plain: Vec<char> = plain.chars().collect();
        lib.update(id, Change::Position(start, 0., 0.1)).unwrap();
        let mut reader = Reader::open(&mut lib, id).unwrap();
        reader.dictionary.enabled = false;
        let mut wrong = vec![];
        let mut kinds = std::collections::HashSet::new();
        for turn in 0..3 {
            if turn > 0 {
                let down = key(Key::PageDown, Modifiers::NONE);
                frame(&mut reader, &mut lib, 0.02, down);
                let began = Instant::now();
                while frame(&mut reader, &mut lib, 0.02, vec![]).2 < Duration::from_secs(1) {
                    std::thread::sleep(Duration::from_millis(4));
                    assert!(began.elapsed() < Duration::from_secs(30));
                }
            }
            let shapes = frame(&mut reader, &mut lib, 0.02, vec![]).0;
            let mut rows: Vec<(std::ops::Range<usize>, Rect)> = vec![];
            let mut across = HashMap::new();
            let mut foot = 0.;
            for s in &shapes {
                let Shape::Text(t) = &s.shape else {
                    continue;
                };
                let text: Vec<char> = t.galley.text().chars().collect();
                let Some(mut index) = plain.windows(text.len()).position(|w| w == text) else {
                    continue;
                };
                foot = s.clip_rect.bottom();
                for row in &t.galley.rows {
                    let area = Rect::from_min_size(t.pos + row.pos.to_vec2(), row.size);
                    if area.bottom() > 7. && area.top() < foot - 1. {
                        rows.push((index..index + row.glyphs.len(), area));
                        across.extend((0..row.glyphs.len()).map(|n| {
                            let middle = (row.x_offset(n) + row.x_offset(n + 1)) / 2.;
                            (index + n, area.left() + middle)
                        }));
                    }
                    index += row.glyphs.len();
                }
            }
            let floor = size.y - 21.;
            let lowest = rows.iter().map(|r| r.1.bottom()).fold(0., f32::max);
            let highest = rows.iter().map(|r| r.1.top()).fold(f32::MAX, f32::min);
            assert!(rows.len() > 4 && lowest < foot + 1.5, "{size} {turn}");
            let kind = |range: &std::ops::Range<usize>| {
                let line = plain[..range.start].iter().rposition(|c| *c == '\n');
                let line = &plain[line.map_or(0, |n| n + 1)..];
                line.iter().take(4).collect::<String>()
            };
            kinds.extend(rows.iter().map(|r| (turn, kind(&r.0))));
            let mut spots = vec![];
            for (range, area) in &rows {
                spots.extend([6., size.x - 24.].map(|x| pos2(x, area.center().y)));
                if kind(range) == "Cell" {
                    spots.push(pos2(area.left() + 30., area.bottom() + 40.));
                }
            }
            let cut = rows
                .iter()
                .any(|r| r.1.bottom() == lowest && r.1.left() > size.x / 2.);
            for x in [6., 40., size.x / 2. + 1., size.x - 24.] {
                spots.extend([(lowest + 3.).min(floor), floor].map(|y| pos2(x, y)));
            }
            for (n, at) in spots.into_iter().enumerate() {
                let far = |area: &Rect| {
                    let gap = (area.min - at).max(at - area.max).max(Vec2::ZERO);
                    (gap.y, gap.x)
                };
                let near = rows
                    .iter()
                    .map(|r| far(&r.1))
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
                    .unwrap();
                let cell = rows.iter().find(|(range, area)| {
                    kind(range) == "Cell"
                        && (area.left() - 9.0..size.x / 2.).contains(&at.x)
                        && (at.y > lowest && cut
                            || at == pos2(area.left() + 30., area.bottom() + 40.))
                });
                let (button, clicks) = if n.is_multiple_of(4) {
                    (PointerButton::Primary, 2)
                } else {
                    (PointerButton::Secondary, 1)
                };
                reader.shut = None;
                lib.books[0].ribbon = None;
                frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(at)]);
                for pressed in [true, false].repeat(clicks) {
                    frame(&mut reader, &mut lib, 0.02, press(at, button, pressed));
                }
                frame(&mut reader, &mut lib, 0.02, key(Key::S, Modifiers::NONE));
                let mark = lib.books[0].ribbon;
                let row = rows.iter().find(|r| mark.is_some_and(|m| r.0.contains(&m)));
                let right = row.is_some_and(|r| {
                    let close = (across[&mark.unwrap()] - at.x).abs() < 40.;
                    let line = match cell {
                        Some(cell) => r == cell,
                        None => far(&r.1) == near,
                    };
                    line && (close || !(r.1.left()..r.1.right()).contains(&at.x))
                });
                if !right {
                    let text = mark.map(|m| plain[m..].iter().take(24).collect::<String>());
                    wrong.push(format!("{size} {turn} {button:?} {at} {text:?}"));
                }
            }
            let middle = rows
                .iter()
                .filter(|r| r.0.len() > 12)
                .min_by_key(|r| (r.1.center().y - size.y / 2.).abs() as i32)
                .unwrap();
            let from = pos2(middle.1.left() + 60., middle.1.center().y);
            for (x, y) in [
                (size.x - 100., (lowest + 3.).min(floor)),
                (size.x - 100., size.y + 90.),
                (size.x - 100., -90.),
                (120., size.y + 90.),
                (120., -90.),
            ] {
                let to = pos2(x, y);
                reader.shut = None;
                lib.books[0].ribbon = None;
                frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(from)]);
                for (at, pressed) in [(from, true), (to, false)] {
                    frame(&mut reader, &mut lib, 0.02, vec![Event::PointerMoved(at)]);
                    let click = press(at, PointerButton::Primary, pressed);
                    frame(&mut reader, &mut lib, 0.02, click);
                }
                let copied = frame(&mut reader, &mut lib, 0.02, vec![Event::Copy]).1;
                let copied: Vec<char> = copied.unwrap().chars().collect();
                frame(&mut reader, &mut lib, 0.02, key(Key::S, Modifiers::NONE));
                let mark = lib.books[0].ribbon;
                let found = plain.windows(copied.len()).position(|w| w == copied);
                let ends = found.map(|n| [n, n + copied.len()]).unwrap();
                let row = rows.iter().find(|r| mark.is_some_and(|m| r.0.contains(&m)));
                let sight = |n: &usize| rows.iter().any(|r| (r.0.start..r.0.end + 2).contains(n));
                let edge = row.is_some_and(|r| {
                    if y < 0. {
                        ends[0].abs_diff(r.0.start) < 2 && r.1.top() == highest
                    } else {
                        ends[1].abs_diff(r.0.end) < 2 && r.1.bottom() == lowest
                    }
                });
                let right = row.is_some() && ends.iter().all(sight) && (edge || x == 120.);
                if !right {
                    let copied: String = copied.iter().collect();
                    wrong.push(format!("{size} {turn} drag {to} {mark:?} {copied}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
        kinds
    };
    let [wide, small] = std::thread::scope(|threads| {
        let wide = threads.spawn(|| check(vec2(900., 700.), "Chapter One"));
        let small = threads.spawn(|| check(vec2(560., 500.), "Part 1"));
        [wide, small].map(|thread| thread.join().unwrap())
    });
    for kind in ["Line", "Vers", "Part", "Cell"] {
        assert!((0..3).any(|turn| wide.contains(&(turn, kind.to_owned()))));
    }
    let cells = [0, 1, 2].map(|turn| small.contains(&(turn, "Cell".to_owned())));
    assert_eq!(cells, [true, true, false]);
}

#[test]
fn right_clicks_select_words_and_nothing_else() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let paragraph = |n: usize| {
        format!(
            "Row {n} holds a quiet garden beside the river, and the long road home bends twice before the water, then it wraps onto a second line with pears."
        )
    };
    let body: String = (0..60)
        .map(|n| format!("<p>{}</p>", paragraph(n)))
        .collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    reader.dictionary.enabled = false;
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let covered = std::cell::Cell::new(false);
    let active = std::cell::Cell::new(true);
    let frame = |reader: &mut Reader, lib: &mut Library, wait: f64, events: Vec<Event>| {
        time.set(time.get() + wait);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let mut look = Appearance::default();
                let [active, covered] = [active.get(), covered.get()];
                reader
                    .show(ui, lib, &mut look, active, false, covered)
                    .unwrap();
            });
        });
        let mut words = vec![];
        let mut labels = HashMap::new();
        for s in &out.shapes {
            if let Shape::Text(t) = &s.shape {
                if t.galley.text().starts_with("Row ") {
                    words.push((t.pos, t.galley.clone()));
                } else {
                    let middle = t.visual_bounding_rect().center();
                    labels.insert(t.galley.text().to_owned(), middle);
                }
            }
        }
        let copied = out.platform_output.commands.iter().find_map(|c| match c {
            OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        });
        (words, labels, copied, lib.books[0].ribbon)
    };
    let press = |pos, button, pressed| {
        vec![Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        }]
    };
    let [left, right] = [PointerButton::Primary, PointerButton::Secondary];
    let key = |key, modifiers| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
            .to_vec()
    };
    let page = frame(&mut reader, &mut lib, 0.01, vec![]).0;
    let find = |n: usize, words: &str, skip: usize| {
        let (pos, galley) = &page[n];
        let at = paragraph(n).find(words).unwrap() + skip;
        let row = &galley.rows[0];
        assert!(at < row.glyphs.len());
        *pos + row.pos.to_vec2() + vec2(row.x_offset(at) + 1., row.size.y / 2.)
    };
    let tap = |reader: &mut Reader, lib: &mut Library, at: Pos2, button| {
        reader.shut = None;
        frame(reader, lib, 1., vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            frame(reader, lib, 0.02, press(at, button, pressed));
        }
        let labels = frame(reader, lib, 0.02, vec![]).1;
        assert_eq!(reader.bar.is_some(), labels.contains_key("Copy"));
        labels.contains_key("I Stopped Here")
    };
    let [from, to] = [find(1, "garden", 0), find(1, "river", 5)];
    frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(from)]);
    frame(&mut reader, &mut lib, 0.02, press(from, left, true));
    frame(&mut reader, &mut lib, 0.02, vec![Event::PointerMoved(to)]);
    frame(&mut reader, &mut lib, 0.02, press(to, left, false));
    let dragged = frame(&mut reader, &mut lib, 0.02, vec![Event::Copy]).2;
    assert_eq!(dragged.as_deref(), Some("garden beside the river"));
    for at in [find(1, "beside", 3), find(1, "garden", 0)] {
        assert!(tap(&mut reader, &mut lib, at, right));
        let copied = frame(&mut reader, &mut lib, 0.02, vec![Event::Copy]).2;
        assert_eq!(copied, dragged);
    }
    let road = find(4, "river", 2);
    assert!(tap(&mut reader, &mut lib, road, right));
    let bar = reader.bar.unwrap();
    assert!(tap(&mut reader, &mut lib, bar.center(), right));
    assert_eq!(reader.bar, Some(bar));
    for (spot, hidden) in [
        (pos2(450., 20.), true),
        (pos2(897., 400.), false),
        (pos2(450., 698.), false),
    ] {
        covered.set(hidden);
        assert!(!tap(&mut reader, &mut lib, spot, right), "{spot}");
        covered.set(false);
        assert!(reader.bar.is_none(), "{spot}");
    }
    active.set(false);
    assert!(!tap(&mut reader, &mut lib, find(2, "quiet", 1), right));
    active.set(true);
    let (still, _, copied, _) = frame(&mut reader, &mut lib, 0.02, vec![Event::Copy]);
    assert_eq!(copied.as_deref(), Some("river"));
    for (now, then) in still.iter().zip(&page) {
        assert_eq!(now.0, then.0);
    }
    for (between, expected) in [(None, Some("quiet")), (Some(right), None)] {
        let at = find(2, "quiet", 1);
        reader.shut = None;
        frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(at)]);
        let buttons = [Some(left), between, Some(left)];
        for button in buttons.into_iter().flatten() {
            for pressed in [true, false] {
                frame(&mut reader, &mut lib, 0.02, press(at, button, pressed));
            }
        }
        let copied = frame(&mut reader, &mut lib, 0.02, vec![Event::Copy]).2;
        assert_eq!(copied.as_deref(), expected, "{between:?}");
    }
    let [from, to] = [find(5, "quiet", 0), find(5, "river", 5)];
    frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(from)]);
    frame(&mut reader, &mut lib, 0.02, press(from, left, true));
    let middle = find(5, "beside", 2);
    for pressed in [true, false] {
        frame(&mut reader, &mut lib, 0.02, press(middle, right, pressed));
        assert!(reader.bar.is_none());
    }
    frame(&mut reader, &mut lib, 0.02, vec![Event::PointerMoved(to)]);
    frame(&mut reader, &mut lib, 0.02, press(to, left, false));
    let copied = frame(&mut reader, &mut lib, 0.02, vec![Event::Copy]).2;
    assert_eq!(copied.as_deref(), Some("quiet garden beside the river"));
    frame(&mut reader, &mut lib, 0.02, key(Key::A, Modifiers::COMMAND));
    for _ in 0..2 {
        let (_, labels, _, ribbon) =
            frame(&mut reader, &mut lib, 0.02, key(Key::S, Modifiers::NONE));
        assert!(!labels.contains_key("I Stopped Here") && ribbon.is_none());
    }
    let at = find(3, "quiet", 1);
    reader.shut = None;
    frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(at)]);
    frame(&mut reader, &mut lib, 0.02, press(at, right, true));
    let (_, labels, ..) = frame(&mut reader, &mut lib, 0.02, press(at, right, false));
    for (name, shown) in [
        ("Too long to keep", true),
        ("I Stopped Here", true),
        ("Copy", true),
        ("Keep", false),
    ] {
        assert_eq!(labels.contains_key(name), shown, "{name}");
    }
    let held = frame(&mut reader, &mut lib, 0.02, key(Key::S, Modifiers::CTRL)).3;
    assert_eq!(held, None);
    let ribbon = frame(&mut reader, &mut lib, 0.02, key(Key::S, Modifiers::NONE)).3;
    let spot = 12 + (0..3).map(|n| paragraph(n).len() + 1).sum::<usize>();
    assert_eq!(ribbon, Some(spot + paragraph(3).find("quiet").unwrap() + 1));
    let copied = frame(&mut reader, &mut lib, 0.02, vec![Event::Copy]).2;
    assert_eq!(copied, None);
    let again = frame(&mut reader, &mut lib, 0.02, key(Key::S, Modifiers::NONE)).3;
    assert_eq!(again, ribbon);
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0., -3.),
        modifiers: Modifiers::NONE,
    };
    let began = Instant::now();
    frame(&mut reader, &mut lib, 0.02, vec![wheel.clone()]);
    let at = pos2(300., 350.);
    let mut caught = false;
    while !caught {
        assert!(began.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(2));
        let before = frame(&mut reader, &mut lib, 0.02, vec![]).0;
        caught = before[0].1.text() != page[0].1.text() || before[0].0 != page[0].0;
    }
    frame(&mut reader, &mut lib, 0.02, press(at, right, true));
    let stopped = frame(&mut reader, &mut lib, 0.02, press(at, right, false)).0;
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(4));
        let (now, labels, ..) = frame(&mut reader, &mut lib, 0.02, vec![]);
        assert!(labels.contains_key("I Stopped Here"));
        assert_eq!(now[0].0, stopped[0].0);
    }
    let copied = frame(&mut reader, &mut lib, 0.02, vec![Event::Copy])
        .2
        .unwrap();
    assert!(!copied.is_empty() && copied.chars().all(|c| c.is_alphanumeric()));
    assert!(tap(&mut reader, &mut lib, at, right));
    let spot = reader.bar.unwrap().center();
    let mut events = press(spot, right, true);
    events.push(Event::PointerMoved(spot + vec2(0., 160.)));
    reader.shut = None;
    frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(spot)]);
    frame(&mut reader, &mut lib, 0.02, events);
    frame(&mut reader, &mut lib, 0.02, press(spot, right, false));
    assert!(reader.bar.is_some_and(|bar| bar.contains(spot)));
    let again = frame(&mut reader, &mut lib, 0.02, vec![Event::Copy]).2;
    assert_eq!(again.unwrap(), copied);
    assert!(tap(&mut reader, &mut lib, at, right));
    for turned in [false, true] {
        reader.shut = None;
        frame(&mut reader, &mut lib, 1., vec![Event::PointerMoved(spot)]);
        let mut events = press(spot, right, true);
        events.extend(turned.then(|| wheel.clone()));
        frame(&mut reader, &mut lib, 0.02, events);
        frame(&mut reader, &mut lib, 0.02, press(spot, right, false));
        assert_eq!(reader.bar.is_none(), turned);
    }
}

#[test]
fn stopped_line_stays_one_line_in_every_layout() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let filler = "Slow roots drink the patient rain and the old wall keeps its warmth";
    let body = format!(
        "<p>Zebra {filler} until {filler}.</p><p>{filler}, {filler}, walnut {filler} and then {filler}, yonder.</p><table><tr><td>April</td><td>Onions with {filler} and a cinder path beside them</td></tr></table><p>{filler}.</p>"
    );
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let mut time = 0.;
    let mut frame = |reader: &mut Reader,
                     lib: &mut Library,
                     [width, ratio]: [f32; 2],
                     zoom: i32,
                     events: Vec<Event>| {
        time += 1.;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 4000.))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(ratio);
        let mut look = Appearance {
            zoom,
            ..Appearance::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader.show(ui, lib, &mut look, true, false, false).unwrap();
            });
        })
    };
    let line = |out: &FullOutput, word: &str| {
        let found = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) => {
                let text = t.galley.text();
                let at = text[..text.find(word)?].chars().count() + word.len() / 2;
                let mut index = 0;
                t.galley.rows.iter().find_map(|row| {
                    let begun = index;
                    index += row.glyphs.len();
                    let left = t.pos + row.pos.to_vec2();
                    (begun..index).contains(&at).then(|| {
                        let middle = vec2(row.x_offset(at - begun) + 1., row.size.y / 2.);
                        (left + middle, Rect::from_min_size(left, row.size))
                    })
                })
            }
            _ => None,
        });
        found.unwrap_or_else(|| panic!("{word}"))
    };
    let mut wrapped = std::collections::HashSet::new();
    for word in ["Chapter", "Zebra", "walnut", "yonder", "cinder"] {
        let mut reader = Reader::open(&mut lib, id).unwrap();
        let page = frame(&mut reader, &mut lib, [900., 1.], 100, vec![]);
        let at = line(&page, word).0;
        for pressed in [true, false] {
            let click = Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(&mut reader, &mut lib, [900., 1.], 100, vec![click]);
        }
        let keys = [true, false].map(|pressed| Event::Key {
            key: Key::S,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        frame(&mut reader, &mut lib, [900., 1.], 100, keys.to_vec());
        for width in [560., 900., 1500.] {
            for (zoom, ratio) in [(75, 1.), (100, 1.25), (135, 1.5), (200, 2.), (100, 1.)] {
                let case = format!("{word} {width} {zoom} {ratio}");
                let shown = frame(&mut reader, &mut lib, [width, ratio], zoom, vec![]);
                let (at, row) = line(&shown, word);
                let mut edges = vec![];
                let mut band = Rect::NOTHING;
                for s in &shown.shapes {
                    if let Shape::Mesh(mesh) = &s.shape {
                        for quad in mesh.vertices.chunks(4) {
                            let area = Rect::from_two_pos(quad[0].pos, quad[3].pos);
                            band = band.union(area);
                            if quad[0].color.a() == 255 {
                                edges.push(area);
                            }
                        }
                    }
                }
                assert!(edges.len() as f32 > row.height() * ratio * 0.9, "{case}");
                assert!(edges.windows(2).all(|pair| {
                    (pair[0].bottom() - pair[1].top()).abs() < 0.01
                        && pair[0].left() == pair[1].left()
                }));
                assert!((band.center().y - at.y).abs() < 1.2, "{case} {band:?} {at}");
                assert!(band.height() < row.height(), "{case}");
                assert!(band.left() < row.left() && band.left() >= 0., "{case}");
                assert!(band.right() <= width - 17.5, "{case} {band:?}");
                let column = (width - 64.).min(960.);
                let start = (width - column) / 2.;
                let (start, wide) = if word == "cinder" {
                    (start + column / 2., column / 2.)
                } else {
                    (start - 9., column + 18.)
                };
                assert!((band.left() - start).abs() < 0.6, "{case} {band:?} {start}");
                assert!((band.width() - wide).abs() < 1.6, "{case} {band:?} {wide}");
                wrapped.insert((word, row.top() as i32));
            }
        }
    }
    assert!(wrapped.len() > 20, "{wrapped:?}");
}

#[test]
fn stopped_line_moves_exactly_with_its_words() {
    let paragraph = |n: usize| {
        format!(
            "Row {n} holds a quiet garden beside the river, and the long road home bends twice before the water, then it wraps onto a second line."
        )
    };
    let plain = (0..90).fold("Chapter One\n".to_owned(), |text, n| {
        text + &paragraph(n) + "\n"
    });
    let glide = |ratio: f32| {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        let path = home.path().join("test.fb2");
        let body: String = (0..90)
            .map(|n| format!("<p>{}</p>", paragraph(n)))
            .collect();
        fs::write(
            &path,
            STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
        )
        .unwrap();
        let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
        let id = lib.import(&path).unwrap();
        let marked = paragraph(3);
        let place = plain.find(&marked).unwrap() + marked.find("second").unwrap();
        lib.update(id, Change::Ribbon(Some(place))).unwrap();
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
        let mut drift = 0f32;
        let mut held: Option<[f32; 2]> = None;
        let mut drifts = vec![];
        let mut tips = 0;
        let [mut still, mut turns] = [0; 2];
        let began = Instant::now();
        while turns < 4 || still < 3 || drifts.len() < 60 {
            assert!(began.elapsed() < Duration::from_secs(30));
            let turn = still > 2 || turns == 0;
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
                focused: true,
                ..Default::default()
            };
            if turn {
                turns += 1;
                still = 0;
                input.events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0., if turns % 2 == 0 { 1. } else { -1. }),
                    modifiers: Modifiers::NONE,
                });
            }
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(ratio);
            reader.laid = None;
            let out = ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    reader
                        .show(ui, &mut lib, &mut Appearance::default(), true, true, false)
                        .unwrap();
                });
                drift = reader.drift.take().map_or(0., |d| -d.3 * ratio);
            });
            if turns == 1 && reader.laid.is_some() {
                continue;
            }
            still = if drift > 0. { 0 } else { still + 1 };
            let row = out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == marked => {
                    let row = &t.galley.rows[1];
                    let top = (t.pos.y * ratio).round() - drift + row.pos.y * ratio;
                    Some([top, top + row.size.y * ratio])
                }
                _ => None,
            });
            let [top, bottom] = row.unwrap();
            let mut strips = vec![];
            for s in &out.shapes {
                if let Shape::Mesh(mesh) = &s.shape {
                    for quad in mesh.vertices.chunks(4) {
                        let area = Rect::from_two_pos(quad[0].pos, quad[3].pos) * ratio;
                        for x in [area.left(), area.right(), area.top(), area.bottom()] {
                            assert!((x - x.round()).abs() < 0.01, "{area:?}");
                        }
                        strips.push((area, f32::from(quad[0].color.a()) / 255.));
                    }
                }
            }
            let edge = strips[0].0.left();
            let mut solid = strips.iter().filter(|s| s.0.left() == edge);
            let first = *solid.next().unwrap();
            let last = *solid.next_back().unwrap();
            assert_eq!(first.0.width(), (3.5 * ratio).round());
            let edges = [first.0.bottom() - first.1, last.0.top() + last.1];
            let gaps = [edges[0] - top, bottom - edges[1]];
            let then = *held.get_or_insert(gaps);
            for (now, then) in gaps.into_iter().zip(then) {
                assert!((now - then).abs() < 0.02, "{ratio} {drift} {now} {then}");
                assert!(now > -0.6 && now < 3., "{ratio} {now}");
            }
            let height = edges[1] - edges[0];
            let far = strips.iter().map(|s| s.0.right()).fold(0., f32::max);
            let full = strips
                .iter()
                .find(|s| s.0.width() > 99. && s.0.top() > top + height / 3.)
                .unwrap()
                .1;
            for (area, _) in strips.iter().filter(|s| s.0.width() > 99.) {
                let y = area.center().y;
                if area.top() < edges[0] || area.bottom() > edges[1] {
                    continue;
                }
                let part = strips
                    .iter()
                    .find(|s| s.0.top() == area.top() && s.0.left() == area.right())
                    .map_or(0., |s| s.1 / full);
                let tip = area.right() + part;
                let slant = ((y - edges[0]) / height * 2. - 1.).abs();
                let expected = far - height * 0.32 * (1. - slant);
                assert!((tip - expected).abs() < 0.05, "{ratio} {tip} {expected}");
                tips += 1;
            }
            if drift > 0. {
                drifts.push(drift);
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        assert!(tips > 1000, "{tips}");
        for part in [0.0..0.3, 0.3..0.7, 0.7..1.0] {
            assert!(drifts.iter().any(|d| part.contains(d)), "{drifts:?}");
        }
    };
    std::thread::scope(|threads| {
        for ratio in [1., 1.25, 1.5] {
            let glide = &glide;
            threads.spawn(move || glide(ratio));
        }
    });
}

#[test]
fn stopped_line_keeps_every_page_readable() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let kept = Passage {
        start: 18,
        stop: 24,
        words: "& last".into(),
        thoughts: vec![],
        kept: 1,
        seen: 0,
        resting: false,
    };
    lib.update(id, Change::Passages(vec![kept])).unwrap();
    lib.update(id, Change::Ribbon(Some(13))).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let level = |rgb: [f32; 3]| {
        let [r, g, b] = rgb.map(|v| {
            let v = v / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let contrast = |a: [f32; 3], b: [f32; 3]| {
        let [a, b] = [level(a), level(b)];
        a.max(b) / a.min(b)
    };
    let mut pages: Vec<([u8; 3], [u8; 3])> = THEMES.iter().map(|t| (t.1, t.2)).collect();
    let mut seed = 7u32;
    while pages.len() < 400 {
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        };
        pages.push(([(); 3].map(|_| next()), [(); 3].map(|_| next())));
    }
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let mut tints = std::collections::HashSet::new();
    let mut washes = std::collections::HashSet::new();
    for (n, (paper, ink)) in pages.into_iter().enumerate() {
        let mut look = Appearance {
            paper,
            ink,
            ..Appearance::default()
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            focused: true,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, &mut lib, &mut look, true, false, false)
                    .unwrap();
            });
        });
        let quads: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .flat_map(|mesh| mesh.vertices.chunks(4))
            .map(|c| (Rect::from_two_pos(c[0].pos, c[3].pos), c[0].color))
            .collect();
        let [paper, ink] = [paper, ink].map(|rgb| rgb.map(f32::from));
        let over = |under: [f32; 3], c: Color32| {
            let left = 1. - f32::from(c.a()) / 255.;
            [
                f32::from(c.r()) + under[0] * left,
                f32::from(c.g()) + under[1] * left,
                f32::from(c.b()) + under[2] * left,
            ]
        };
        let edge = quads.iter().find(|q| q.1.a() == 255).unwrap().1;
        let edge = [edge.r(), edge.g(), edge.b()].map(f32::from);
        let [brick, coral] = [[154., 56., 36.], [226., 138., 106.]];
        let best = contrast(paper, brick).max(contrast(paper, coral));
        assert_eq!(contrast(paper, edge), best, "{n}");
        let own = contrast(paper, ink);
        let floor = 4.5f32.min(own * 0.9);
        let band = quads.iter().find(|q| q.0.width() > 700.).unwrap().1;
        let reached = contrast(over(paper, band), ink);
        assert!(reached >= floor - 0.05, "{n} {reached} {floor}");
        let gold = quads
            .iter()
            .find(|q| q.0.height() > 9. && q.0.width() < 300.);
        if let Some((_, gold)) = gold {
            let both = contrast(over(over(paper, band), *gold), ink);
            assert!(both >= floor - 0.05, "{n} {both} {floor}");
            washes.insert(gold.a());
        }
        if n < 4 {
            assert!(best > 3. && band.a() == 61 && gold.is_some(), "{n}");
        }
        tints.insert(band.a());
    }
    assert!(tints.len() > 3 && washes.len() > 3, "{tints:?} {washes:?}");
}

#[test]
fn stopped_line_unrolls_when_the_book_opens_and_then_rests() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let line = "Slow roots drink the patient rain.";
    let body = format!("<p>{line}</p>").repeat(8);
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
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
    let frame = |reader: &mut Reader, lib: &mut Library, animate: bool| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            focused: true,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, animate, false)
                    .unwrap();
            });
        });
        let middles: Vec<f32> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == line => Some(t.pos.y + t.galley.size().y / 2.),
                _ => None,
            })
            .collect();
        assert_eq!(middles.len(), 8);
        let mut bands = [(0f32, 0); 8];
        for s in &out.shapes {
            if let Shape::Mesh(mesh) = &s.shape {
                for quad in mesh.vertices.chunks(4) {
                    let area = Rect::from_two_pos(quad[0].pos, quad[3].pos);
                    let near = |y: &f32| (y - area.center().y).abs() < 20.;
                    let row = &mut bands[middles.iter().position(near).unwrap()];
                    *row = (row.0.max(area.right()), row.1.max(quad[0].color.a()));
                }
            }
        }
        let delay = out.viewport_output[&ViewportId::ROOT].repaint_delay;
        (bands, delay)
    };
    let place = |n: usize| 12 + n * (line.len() + 1) + 5;
    let calm = Duration::from_secs(60);
    let mut reader = Reader::open(&mut lib, id).unwrap();
    for _ in 0..3 {
        frame(&mut reader, &mut lib, true);
    }
    let none = [(0., 0); 8];
    let (bands, delay) = frame(&mut reader, &mut lib, true);
    assert!(bands == none && delay > calm);
    lib.update(id, Change::Ribbon(Some(place(2)))).unwrap();
    let mut reader = Reader::open(&mut lib, id).unwrap();
    let begun = Instant::now();
    let (bands, delay) = frame(&mut reader, &mut lib, true);
    let due = reader.laid.unwrap();
    assert!(due > begun + Duration::from_millis(200) && delay < calm);
    assert!(due < Instant::now() + Duration::from_millis(300));
    assert!(bands == none || Instant::now() > due);
    for age in [0, 40, 90, 160, 260, 380] {
        let at = Instant::now() - Duration::from_millis(age);
        reader.laid = Some(at);
        let least = at.elapsed();
        let (bands, delay) = frame(&mut reader, &mut lib, true);
        let most = at.elapsed();
        let [least, most] = [least, most].map(|age| {
            let t = (age.as_secs_f32() / 0.48).min(1.);
            23. + 854. * (1. - (1. - t).powi(3))
        });
        assert!(delay < calm || reader.laid.is_none());
        let width = bands[2].0.max(23.);
        assert!((least - 2.0..most + 2.).contains(&width), "{width} {age}");
    }
    reader.laid = Some(Instant::now() - Duration::from_secs(1));
    frame(&mut reader, &mut lib, true);
    assert!(reader.laid.is_none());
    frame(&mut reader, &mut lib, true);
    let (whole, delay) = frame(&mut reader, &mut lib, true);
    assert!(delay > calm && (whole[2].0 - 877.).abs() < 1. && whole[2].1 == 255);
    lib.update(id, Change::Ribbon(Some(place(4)))).unwrap();
    frame(&mut reader, &mut lib, true);
    assert_eq!(reader.loose.map(|l| l.0), Some(place(2)));
    let at = Instant::now() - Duration::from_millis(80);
    reader.laid = Some(at);
    reader.loose = Some((place(2), at, 1.));
    let (bands, _) = frame(&mut reader, &mut lib, true);
    if at.elapsed() < Duration::from_millis(190) {
        assert!((1..160).contains(&bands[2].1), "{bands:?}");
        assert!((bands[2].0 - whole[2].0).abs() < 1. && bands[4].0 > 100.);
        assert!(bands[4].0 < 870. && bands[4].1 == 255, "{bands:?}");
    }
    let past = Instant::now() - Duration::from_secs(1);
    reader.laid = Some(past);
    reader.loose = Some((place(2), past, 1.));
    frame(&mut reader, &mut lib, true);
    frame(&mut reader, &mut lib, true);
    let (bands, delay) = frame(&mut reader, &mut lib, true);
    assert!(delay > calm && bands[2].1 == 0 && bands[4] == whole[2]);
    lib.update(id, Change::Ribbon(None)).unwrap();
    frame(&mut reader, &mut lib, true);
    assert!(reader.laid.is_none() && reader.loose.is_some());
    reader.loose = Some((place(4), past, 1.));
    for _ in 0..2 {
        frame(&mut reader, &mut lib, true);
    }
    let (bands, delay) = frame(&mut reader, &mut lib, true);
    assert!(bands == none && delay > calm);
    lib.update(id, Change::Ribbon(Some(place(6)))).unwrap();
    frame(&mut reader, &mut lib, true);
    lib.update(id, Change::Ribbon(None)).unwrap();
    let at = Instant::now() - Duration::from_millis(90);
    reader.laid = Some(at);
    let (bands, _) = frame(&mut reader, &mut lib, true);
    let grown = (at.elapsed().as_secs_f32() / 0.48).min(1.);
    let most = 23. + 854. * (1. - (1. - grown).powi(3));
    assert!((400.0..most + 2.).contains(&bands[6].0), "{bands:?} {most}");
    let (still, _) = frame(&mut reader, &mut lib, true);
    assert!(reader.loose.is_none() || still[6].0 == bands[6].0);
    for spot in [Some(place(1)), Some(place(5)), None, Some(place(3))] {
        lib.update(id, Change::Ribbon(spot)).unwrap();
        for _ in 0..3 {
            let (bands, _) = frame(&mut reader, &mut lib, false);
            let lit: Vec<_> = (0..bands.len()).filter(|n| bands[*n].1 > 0).collect();
            let expected: Vec<_> = spot.iter().map(|at| (at - 12) / (line.len() + 1)).collect();
            assert_eq!(lit, expected);
            assert!(lit.iter().all(|n| bands[*n] == whole[2]));
        }
        assert!(reader.laid.is_none() && reader.loose.is_none());
    }
    let mut reader = Reader::open(&mut lib, id).unwrap();
    assert_eq!(frame(&mut reader, &mut lib, false).0[3], whole[2]);
}

#[test]
fn failed_marks_leave_the_selection_for_another_try() {
    use eframe::App as _;
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    fs::write(&path, STORY.replace("First", "Quiet garden paths")).unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let meta = lib.books[0].dir.join("metadata.db");
    let away = meta.with_extension("away");
    let mut reader = Reader::open(&mut lib, id).unwrap();
    reader.dictionary.enabled = false;
    let mut app = App::new(
        home.path().into(),
        Some(lib),
        Appearance::default(),
        Dialog::None,
        String::new(),
    );
    app.launch = Entrance::DURATION;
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
    let mut window = eframe::Frame::_new_kittest();
    let time = std::cell::Cell::new(0.);
    let mut frame = |app: &mut App, events: Vec<Event>| {
        time.set(time.get() + 0.01);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 800.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.update(ctx, &mut window))
    };
    let key = |key| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .to_vec()
    };
    let page = frame(&mut app, vec![]);
    app.reader.as_mut().unwrap().opened -= Duration::from_secs(1);
    frame(&mut app, vec![]);
    let at = page
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with("Quiet garden paths") => {
                let row = &t.galley.rows[0];
                Some(t.pos + row.pos.to_vec2() + vec2(row.x_offset(8), row.size.y / 2.))
            }
            _ => None,
        })
        .unwrap();
    for (title, ribbon) in [
        ("Couldn’t mark this line\n", Some(20)),
        ("Couldn’t remove this mark\n", None),
    ] {
        let last = app.lib.as_ref().unwrap().books[0].ribbon;
        app.reader.as_mut().unwrap().shut = None;
        for pressed in [true, false] {
            let click = Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(&mut app, vec![Event::PointerMoved(at), click]);
        }
        fs::rename(&meta, &away).unwrap();
        for _ in 0..2 {
            assert!(app.reader.as_ref().unwrap().bar.is_some());
            frame(&mut app, key(Key::S));
            assert!(app.error.starts_with(title), "{}", app.error);
            assert_eq!(app.lib.as_ref().unwrap().books[0].ribbon, last);
            frame(&mut app, vec![]);
            assert!(app.reader.as_ref().unwrap().bar.is_none());
            frame(&mut app, key(Key::Escape));
            assert!(app.error.is_empty() && app.reader.is_some());
            frame(&mut app, vec![]);
        }
        fs::rename(&away, &meta).unwrap();
        frame(&mut app, key(Key::S));
        assert!(app.error.is_empty());
        assert_eq!(app.lib.as_ref().unwrap().books[0].ribbon, ribbon);
        frame(&mut app, vec![]);
        assert!(app.reader.as_ref().unwrap().bar.is_none());
    }
}

#[test]
fn books_open_where_reading_stopped_and_never_at_the_mark() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let body: String = (0..120)
        .map(|n| format!("<p>Row {n} holds a quiet garden beside the river.</p>"))
        .collect();
    fs::write(
        &path,
        STORY.replace("<p>First &amp; <emphasis>last</emphasis>.</p>", &body),
    )
    .unwrap();
    let mut lib = Library::open(home.path(), root.path(), None, false).unwrap();
    let id = lib.import(&path).unwrap();
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    for name in [
        "Regular",
        "Italic",
        "Bold",
        "BoldItalic",
        "SemiBold",
        "Medium",
    ] {
        fonts.families.insert(
            FontFamily::Name(name.into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    let time = std::cell::Cell::new(0.);
    let frame = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        time.set(time.get() + 0.6);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 700.))),
            time: Some(time.get()),
            focused: true,
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        });
        let mut rows = vec![];
        let mut marked = false;
        for s in &out.shapes {
            match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with("Row ") => {
                    rows.push((t.galley.text().to_owned(), t.pos));
                }
                Shape::Mesh(_) => marked = true,
                _ => {}
            }
        }
        let delay = out.viewport_output[&ViewportId::ROOT].repaint_delay;
        (rows, marked, delay)
    };
    let key = |key| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .to_vec()
    };
    let rest = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        let began = Instant::now();
        let mut shown = frame(reader, lib, events);
        while shown.2 < Duration::from_secs(60) {
            assert!(began.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(4));
            shown = frame(reader, lib, vec![]);
        }
        shown
    };
    let place = |lib: &Library| {
        let books = "SELECT anchor||' '||shift||' '||progress FROM books";
        let place = lib.db.query_row(books, [], |r| r.get::<_, String>(0));
        place.unwrap()
    };
    let mut reader = Reader::open(&mut lib, id).unwrap();
    for _ in 0..2 {
        rest(&mut reader, &mut lib, key(Key::PageDown));
    }
    let (rows, marked, _) = rest(&mut reader, &mut lib, vec![]);
    let saved = place(&lib);
    assert!(!marked);
    let at = rows[3].1 + vec2(60., 12.);
    for pressed in [true, false] {
        let click = Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut reader, &mut lib, vec![click]);
    }
    let after = rest(&mut reader, &mut lib, key(Key::S));
    assert!(after.1 && after.0 == rows && place(&lib) == saved);
    let ribbon = lib.books[0].ribbon;
    assert!(ribbon.is_some());
    for turn in [Key::PageDown, Key::PageUp, Key::PageUp] {
        let last = rest(&mut reader, &mut lib, key(turn)).0;
        let saved = place(&lib);
        drop(reader);
        drop(lib);
        lib = Library::open(home.path(), root.path(), None, true).unwrap();
        assert_eq!(lib.books[0].ribbon, ribbon);
        reader = Reader::open(&mut lib, id).unwrap();
        let (shown, marked, _) = rest(&mut reader, &mut lib, vec![]);
        assert_eq!(shown, last);
        assert_eq!(place(&lib), saved);
        assert_eq!(marked, shown.iter().any(|row| row.0 == rows[3].0));
        lib.update(id, Change::Ribbon(None)).unwrap();
        let mut plain = Reader::open(&mut lib, id).unwrap();
        assert_eq!(rest(&mut plain, &mut lib, vec![]).0, last);
        lib.update(id, Change::Ribbon(ribbon)).unwrap();
        assert_eq!(place(&lib), saved);
    }
}

#[test]
fn selection_bar_fits_the_smallest_window() {
    let home = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = home.path().join("test.fb2");
    let line = "Slow roots drink the patient rain.";
    let body = format!("<p>{line}</p>").repeat(200);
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
    for (key, bytes) in [
        (
            "Medium",
            include_bytes!(concat!(env!("OUT_DIR"), "/Inter-500.ttf")).as_slice(),
        ),
        (
            "SemiBold",
            include_bytes!(concat!(env!("OUT_DIR"), "/Inter-600.ttf")).as_slice(),
        ),
        (
            "Regular",
            include_bytes!("../fonts/OpenSans-Regular.ttf").as_slice(),
        ),
        (
            "Bold",
            include_bytes!("../fonts/OpenSans-Bold.ttf").as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(key.into(), FontData::from_static(bytes).into());
        let mut family = fonts.families[&FontFamily::Proportional].clone();
        family.insert(0, key.into());
        fonts.families.insert(FontFamily::Name(key.into()), family);
    }
    ctx.set_fonts(fonts);
    let mut time = 0.;
    let mut frame = |reader: &mut Reader, lib: &mut Library, events: Vec<Event>| {
        time += 1.;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(560., 640.))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                reader
                    .show(ui, lib, &mut Appearance::default(), true, false, false)
                    .unwrap();
            });
        })
    };
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for (whole, mark, expected) in [
        (
            false,
            None,
            vec!["Keep", "Add Thought", "I Stopped Here", "Copy"],
        ),
        (
            false,
            Some(20),
            vec!["Keep", "Add Thought", "Remove Mark", "Copy"],
        ),
        (
            true,
            None,
            vec!["Too long to keep", "I Stopped Here", "Copy"],
        ),
    ] {
        lib.update(id, Change::Ribbon(mark)).unwrap();
        for x in [40., 200., 440.] {
            let page = frame(&mut reader, &mut lib, vec![]);
            let first = page.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == line => Some(t.pos.y + 16.),
                _ => None,
            });
            let at = pos2(x, first.unwrap());
            if whole {
                let all = Event::Key {
                    key: Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                };
                frame(&mut reader, &mut lib, vec![all]);
            }
            for pressed in [true, false] {
                frame(&mut reader, &mut lib, vec![press(at, pressed)]);
            }
            let shown = frame(&mut reader, &mut lib, vec![]);
            let bar = reader.bar.unwrap();
            assert!(bar.left() >= 12. && bar.right() <= 540., "{bar:?}");
            assert!(bar.top() >= 56. && bar.bottom() < 600., "{bar:?}");
            let mut last = bar.left() + 11.;
            for name in &expected {
                let area = shown.shapes.iter().find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == *name => Some(t.visual_bounding_rect()),
                    _ => None,
                });
                let area = area.unwrap_or_else(|| panic!("{name}"));
                assert!(bar.contains_rect(area) && area.left() > last, "{name}");
                last = area.right() + 20.;
            }
            assert!(last < bar.right() + 10., "{last} {bar:?}");
            let escape = Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            reader.shut = None;
            frame(&mut reader, &mut lib, vec![escape]);
        }
    }
}
