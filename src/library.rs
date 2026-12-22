use crate::import::Publication;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, params};
use sha2::{Digest, Sha256};
#[cfg(windows)]
use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::{NamedTempFile, tempdir_in};

const CREATE:&str="PRAGMA auto_vacuum=FULL;
BEGIN;
CREATE TABLE books(id INTEGER PRIMARY KEY AUTOINCREMENT,digest TEXT NOT NULL UNIQUE,title TEXT NOT NULL,author TEXT NOT NULL,cover BLOB,content TEXT NOT NULL,anchor INTEGER NOT NULL DEFAULT 0,shift REAL NOT NULL DEFAULT -1000,progress REAL,opened REAL NOT NULL);
CREATE TABLE pictures(book INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,name TEXT NOT NULL,data BLOB NOT NULL,PRIMARY KEY(book,name));
CREATE TABLE state(key TEXT PRIMARY KEY,value);
COMMIT;";
const VOLUME:&str="CREATE TABLE volume.books(digest TEXT PRIMARY KEY,title TEXT NOT NULL,author TEXT NOT NULL,cover BLOB,content TEXT NOT NULL,anchor INTEGER NOT NULL,shift REAL NOT NULL,progress REAL,opened REAL NOT NULL);
CREATE TABLE volume.pictures(name TEXT PRIMARY KEY,data BLOB NOT NULL);";
const FIELDS: &str = "digest,title,author,cover,content,anchor,shift,progress,opened";
const ORDER: &str = "SELECT id,title,author,progress,digest,opened FROM books ORDER BY id=(SELECT id FROM books WHERE progress IS NOT NULL ORDER BY opened DESC LIMIT 1) DESC,opened DESC";

pub struct Book {
    pub id: i64,
    pub title: String,
    pub author: String,
    pub progress: Option<f64>,
    pub digest: String,
    pub dir: PathBuf,
    pub file: Option<PathBuf>,
    opened: f64,
}
pub struct Library {
    pub db: Connection,
    pub folder: PathBuf,
    pub books: Vec<Book>,
    pub recovered: Option<PathBuf>,
}
pub enum Change<'a> {
    Open,
    Position(usize, f32, f64),
    Rename(&'a str),
}
struct Names {
    dir: PathBuf,
    file: String,
}
impl Names {
    fn new(root: &Path, title: &str, digest: &str, ext: &str) -> Result<Self> {
        ensure!(
            digest.len() == 64 && digest.bytes().all(|x| x.is_ascii_hexdigit()),
            "Invalid book identifier"
        );
        let base: String = title.chars().filter(|c| !c.is_whitespace()).collect();
        let clean: String = base
            .chars()
            .filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c))
            .collect();
        let stem: String = clean.trim_matches('.').chars().take(72).collect();
        #[cfg(unix)]
        let stem = &stem[..stem.floor_char_boundary(242)];
        #[cfg(windows)]
        let stem = {
            let mut room = 225usize.saturating_sub(root.as_os_str().encode_wide().count());
            let fits = stem.find(|c: char| {
                let full = room < c.len_utf16();
                room -= c.len_utf16().min(room);
                full
            });
            &stem[..fits.unwrap_or(stem.len())]
        };
        let dir = root.join(format!(
            "{}-{}",
            if stem.is_empty() { "Book" } else { stem },
            &digest[..12]
        ));
        #[cfg(windows)]
        let too_long = dir.join(&base).as_os_str().encode_wide().count() > 254;
        #[cfg(unix)]
        let too_long = base.len() + 1 + ext.len() > 255;
        let upper = base.to_uppercase();
        let device = upper.split('.').next().unwrap_or("");
        let invalid = matches!(device, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || (device.starts_with("COM") || device.starts_with("LPT"))
                && device.chars().count() == 4
                && device.ends_with(|c: char| c.is_ascii_digit() || "¹²³".contains(c))
            || matches!(upper.as_str(), "BOOK" | "UNTITLED" | "UNKNOWN")
            || base.starts_with('.')
            || base.ends_with('.')
            || base != clean
            || !base.chars().any(char::is_alphanumeric)
            || base
                .chars()
                .any(|c| matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'�'))
            || base.chars().count() > 120
            || too_long
            || base.len() >= 32 && base.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-');
        let base = if invalid {
            format!(
                "{:08x}",
                getrandom::u32().map_err(|e| anyhow::anyhow!("{e}"))?
            )
        } else {
            base
        };
        Ok(Self {
            dir,
            file: format!("{base}.{ext}"),
        })
    }
}
struct Local;
impl Local {
    fn new(path: &Path) -> Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        #[cfg(windows)]
        let linked = meta.file_attributes() & 0x400 != 0;
        #[cfg(unix)]
        let linked = meta.is_symlink();
        ensure!(!linked, "Linked library data at {}", path.display());
        Ok(Self)
    }
}
impl Library {
    pub fn open(home: &Path, folder: &Path, origin: Option<&Self>, saved: bool) -> Result<Self> {
        ensure!(
            !saved || folder.is_dir(),
            "Your saved library is missing. Reconnect the drive or choose another library."
        );
        ensure!(
            folder.is_absolute() && folder.is_dir() && !folder.join("metadata.db").exists(),
            "Choose a library folder or an empty folder."
        );
        Local::new(folder)?;
        let index = folder.join("library.db");
        ensure!(!index.is_symlink(), "Linked library index");
        let empty = fs::read_dir(folder)?.all(|entry| {
            entry.is_ok_and(|e| {
                (e.file_name() == ".DS_Store" || e.file_name().eq_ignore_ascii_case("desktop.ini"))
                    && e.file_type().is_ok_and(|t| t.is_file())
            })
        });
        if empty {
            ensure!(
                !saved,
                "Your saved library is missing. Reconnect the drive or choose another library."
            );
            if let Some(old) = origin {
                let temp = tempdir_in(folder)?;
                old.db
                    .backup("main", temp.path().join("library.db"), None)?;
                for book in &old.books {
                    Local::new(&book.dir)?;
                    let target = temp
                        .path()
                        .join(book.dir.file_name().context("Missing folder name")?);
                    fs::create_dir(&target)?;
                    let meta = book.dir.join("metadata.db");
                    Local::new(&meta)?;
                    Connection::open_with_flags(meta, OpenFlags::SQLITE_OPEN_READ_WRITE)?.backup(
                        "main",
                        target.join("metadata.db"),
                        None,
                    )?;
                    if let Some(path) = &book.file {
                        Local::new(path)?;
                        fs::copy(
                            path,
                            target.join(path.file_name().context("Missing file name")?),
                        )?;
                    }
                }
                let mut moved = Vec::new();
                for entry in fs::read_dir(temp.path())? {
                    let entry = entry?;
                    let next = folder.join(entry.file_name());
                    if let Err(e) = fs::rename(entry.path(), &next) {
                        for (from, to) in moved {
                            fs::rename(to, from)?;
                        }
                        return Err(e.into());
                    }
                    moved.push((entry.path(), next));
                }
            }
        }
        let mut volumes = HashMap::<String, (PathBuf, SystemTime)>::new();
        let mut spare = HashMap::new();
        let mut unread = vec![];
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let dir = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let suffix = name.rsplit('-').next().unwrap_or("");
            if !(name.len() == 64 && suffix == name || suffix.len() == 12 && name.contains('-'))
                || !suffix.bytes().all(|b| b.is_ascii_hexdigit())
            {
                continue;
            }
            Local::new(&dir)?;
            let meta = dir.join("metadata.db");
            ensure!(!meta.is_symlink(), "Linked book metadata");
            if !meta.try_exists()? {
                spare.insert(suffix.to_owned(), dir);
                continue;
            }
            Local::new(&meta)?;
            let changed = meta.metadata()?.modified()?;
            let found = Connection::open_with_flags(meta, OpenFlags::SQLITE_OPEN_READ_WRITE)
                .and_then(|data| {
                    data.execute_batch("PRAGMA trusted_schema=OFF")?;
                    data.query_row("SELECT digest FROM books", [], |r| r.get::<_, String>(0))
                });
            let Ok(key) = found else {
                let message = format!(
                    "Couldn’t read the book folder {name}. Close other programs using it or move it out of the library."
                );
                unread.push((message, suffix.to_owned()));
                spare.insert(suffix.to_owned(), dir);
                continue;
            };
            ensure!(
                key.len() == 64
                    && key.bytes().all(|b| b.is_ascii_hexdigit())
                    && key.starts_with(suffix),
                "Invalid book folder {name}"
            );
            if volumes.get(&key).is_none_or(|(_, last)| changed > *last) {
                volumes.insert(key, (dir, changed));
            }
        }
        let mut recovered = None;
        let exists = index.try_exists()?;
        if exists {
            Local::new(&index)?;
        }
        let mut fresh = !exists || index.metadata()?.len() == 0;
        ensure!(exists || unread.is_empty(), "{}", unread[0].0);
        ensure!(
            exists || !volumes.is_empty() || empty,
            "Choose an empty folder or an existing HoverLibrary library."
        );
        let mut db = Connection::open(&index)?;
        if !fresh
            && let Err(err) = db.query_row(
                "SELECT count(*) FROM books a JOIN books b USING(digest) WHERE a.opened>0",
                [],
                |r| r.get::<_, i64>(0),
            )
            && matches!(
                err.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
            )
        {
            if saved {
                drop(db);
                let mut damaged = folder.join("library-damaged.db");
                if damaged.try_exists()? {
                    damaged = folder.join(format!(
                        "library-damaged-{}.db",
                        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
                    ));
                }
                fs::rename(&index, &damaged)?;
                recovered = Some(damaged);
                db = Connection::open(&index)?;
                fresh = true;
            } else {
                return Err(err.into());
            }
        }
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;")?;
        if fresh {
            db.execute_batch(CREATE)?;
        }
        ensure!(
            db.query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN ('books','state','pictures')",
                [],
                |r| r.get::<_, i32>(0)
            )? == 3,
            "Unsupported library."
        );
        db.prepare(&format!("SELECT id,{FIELDS} FROM books LIMIT 0"))?;
        db.prepare("SELECT book,name,data FROM pictures LIMIT 0")?;
        db.prepare("SELECT key,value FROM state LIMIT 0")?;
        for (digest, (dir, _)) in &volumes {
            if db
                .prepare("SELECT 1 FROM books WHERE digest=?")?
                .exists([digest])?
            {
                continue;
            }
            db.execute(
                "ATTACH ? AS volume",
                [dir.join("metadata.db").to_string_lossy()],
            )?;
            let tx = db.transaction()?;
            ensure!(
                tx.execute(
                    &format!("INSERT INTO books({FIELDS}) SELECT {FIELDS} FROM volume.books WHERE digest=?"),
                    [digest]
                )? == 1,
                "Invalid metadata"
            );
            tx.execute(
                "INSERT INTO pictures SELECT ?,name,data FROM volume.pictures",
                [tx.last_insert_rowid()],
            )?;
            tx.commit()?;
            db.execute_batch("DETACH volume")?;
        }
        let mut books = vec![];
        let rows = db
            .prepare(ORDER)?
            .query_map([], |r| {
                Ok(Book {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    author: r.get(2)?,
                    progress: r.get(3)?,
                    digest: r.get(4)?,
                    dir: PathBuf::new(),
                    file: None,
                    opened: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (message, suffix) in unread {
            ensure!(
                rows.iter().any(|b| b.digest.starts_with(&suffix)),
                "{message}"
            );
        }
        for mut book in rows {
            let named = Names::new(folder, &book.title, &book.digest, "fb2")?;
            let stored = volumes.remove(&book.digest);
            let rebuild = stored.is_none();
            let mut dir = stored
                .map(|(dir, _)| dir)
                .or_else(|| spare.remove(&book.digest[..12]))
                .or_else(|| spare.remove(&book.digest))
                .unwrap_or_else(|| named.dir.clone());
            if rebuild {
                let _ = fs::create_dir(&dir);
            }
            Local::new(&dir).with_context(|| format!("Missing folder for “{}”", book.title))?;
            let mut paths = vec![];
            for entry in fs::read_dir(&dir)? {
                let p = entry?.path();
                if p.is_file()
                    && p.extension().is_some_and(|x| {
                        x.eq_ignore_ascii_case("epub") || x.eq_ignore_ascii_case("fb2")
                    })
                {
                    Local::new(&p)?;
                    paths.push(p);
                }
            }
            let mut original = None;
            for p in &paths {
                if paths.len() > 1 || rebuild || p.file_stem().is_some_and(|s| s == "book") {
                    let mut hash = Sha256::new();
                    std::io::copy(&mut fs::File::open(p)?, &mut hash)?;
                    if format!("{:x}", hash.finalize()) != book.digest {
                        continue;
                    }
                }
                original = p.file_name();
                break;
            }
            if rebuild {
                let temp = tempdir_in(folder)?;
                let meta = temp.path().join("metadata.db");
                db.execute("ATTACH ? AS volume", [meta.to_string_lossy()])?;
                db.execute_batch(VOLUME)?;
                db.execute(
                    &format!("INSERT INTO volume.books SELECT {FIELDS} FROM main.books WHERE id=?"),
                    [book.id],
                )?;
                db.execute(
                    "INSERT INTO volume.pictures SELECT name,data FROM main.pictures WHERE book=?",
                    [book.id],
                )?;
                db.execute_batch("DETACH volume")?;
                if fs::rename(meta, dir.join("metadata.db")).is_ok() {
                    let _ = fs::remove_file(dir.join("metadata.db-journal"));
                }
            }
            if dir != named.dir && fs::rename(&dir, &named.dir).is_ok() {
                dir = named.dir;
            }
            let mut file = original.map(|name| dir.join(name));
            if let Some(p) = file
                .as_mut()
                .filter(|p| p.file_stem().is_some_and(|s| s == "book"))
            {
                let target = dir.join(
                    Names::new(
                        folder,
                        &book.title,
                        &book.digest,
                        &p.extension().unwrap_or_default().to_string_lossy(),
                    )?
                    .file,
                );
                if !target.exists() && fs::rename(&*p, &target).is_ok() {
                    *p = target;
                }
            }
            book.dir = dir;
            book.file = file;
            books.push(book);
        }
        fs::create_dir_all(home)?;
        if !saved {
            let mut pref = NamedTempFile::new_in(home)?;
            pref.write_all(folder.to_str().context("Invalid folder path")?.as_bytes())?;
            pref.persist(home.join("library.txt"))?;
        }
        Ok(Self {
            db,
            folder: folder.to_owned(),
            books,
            recovered,
        })
    }

    pub fn import(&mut self, path: &Path) -> Result<i64> {
        ensure!(
            path.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("epub") || x.eq_ignore_ascii_case("fb2")),
            "Only EPUB and FB2 books are supported."
        );
        ensure!(
            path.metadata()?.len() <= 512 * 1024 * 1024,
            "Book exceeds 512 MiB"
        );
        let bytes = fs::read(path)?;
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let ext = if bytes.starts_with(b"PK") {
            "epub"
        } else {
            "fb2"
        };
        if let Some(book) = self.books.iter_mut().find(|b| b.digest == digest) {
            Local::new(&book.dir)?;
            let target = book.file.clone().unwrap_or(
                book.dir
                    .join(Names::new(&self.folder, &book.title, &digest, ext)?.file),
            );
            if !target.try_exists()? {
                let mut tmp = NamedTempFile::new_in(&book.dir)?;
                tmp.write_all(&bytes)?;
                tmp.persist_noclobber(&target)?;
                book.file = Some(target);
            }
            return Ok(book.id);
        }
        let Publication {
            title,
            author,
            cover,
            content,
            pictures,
        } = Publication::new(
            &bytes,
            &path.file_stem().unwrap_or_default().to_string_lossy(),
        )?;
        let names = Names::new(&self.folder, &title, &digest, ext)?;
        let tmp = tempdir_in(&self.folder)?;
        let dir = tmp.path().join("volume");
        fs::create_dir(&dir)?;
        fs::write(dir.join(&names.file), bytes)?;
        let meta = dir.join("metadata.db");
        let data = Connection::open(&meta)?;
        data.execute_batch(&VOLUME.replace("volume.", ""))?;
        drop(data);
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT INTO books(digest,title,author,cover,content,opened) VALUES(?,?,?,?,?,(SELECT MAX(?,COALESCE(MAX(opened),0)+0.001) FROM books))",
            params![digest, title, author, cover, content, now],
        )?;
        let id = tx.last_insert_rowid();
        for (i, raw) in pictures.iter().enumerate() {
            tx.execute(
                "INSERT INTO pictures VALUES(?,?,?)",
                params![id, (i + 1).to_string(), raw],
            )?;
        }
        let mut data = Connection::open(meta)?;
        let backup = data.transaction()?;
        backup.execute(
            "INSERT INTO books VALUES(?,?,?,?,?,0,-1000,NULL,?)",
            params![
                digest,
                title,
                author,
                cover,
                content,
                tx.query_row("SELECT opened FROM books WHERE id=?", [id], |r| r
                    .get::<_, f64>(0))?
            ],
        )?;
        for (i, raw) in pictures.iter().enumerate() {
            backup.execute(
                "INSERT INTO pictures VALUES(?,?)",
                params![(i + 1).to_string(), raw],
            )?;
        }
        backup.commit()?;
        drop(data);
        let pending = if names.dir.is_dir() {
            Local::new(&names.dir)?;
            let _ = fs::remove_file(names.dir.join("metadata.db-journal"));
            [names.file.as_str(), "metadata.db"]
                .map(|part| (dir.join(part), names.dir.join(part)))
                .to_vec()
        } else {
            vec![(dir, names.dir.clone())]
        };
        let mut moved = vec![];
        let result = (|| -> Result<()> {
            for (from, to) in &pending {
                ensure!(
                    !to.try_exists()?,
                    "A different file already uses this name."
                );
                fs::rename(from, to)?;
                moved.push((from, to));
            }
            tx.commit()?;
            Ok(())
        })();
        if let Err(e) = result {
            for (from, to) in moved.into_iter().rev() {
                fs::rename(to, from)?;
            }
            return Err(e);
        }
        self.books.insert(
            usize::from(self.books.first().is_some_and(|b| b.progress.is_some())),
            Book {
                id,
                title,
                author,
                progress: None,
                digest,
                file: Some(names.dir.join(names.file)),
                dir: names.dir,
                opened: self.books.iter().map(|b| b.opened).fold(0., f64::max) + 1.,
            },
        );
        Ok(id)
    }

    pub fn update(&mut self, id: i64, change: Change) -> Result<()> {
        let i = self
            .books
            .iter()
            .position(|b| b.id == id)
            .context("Missing book")?;
        let b = &mut self.books[i];
        Local::new(&b.dir)?;
        let meta = b.dir.join("metadata.db");
        Local::new(&meta)?;
        self.db
            .execute("ATTACH ? AS volume", [meta.to_string_lossy()])?;
        let result = (|| -> Result<()> {
            let tx = self.db.transaction()?;
            match change {
                Change::Rename(title) => {
                    ensure!(!title.trim().is_empty(), "Title cannot be empty");
                    tx.execute("UPDATE books SET title=? WHERE id=?", params![title, id])?;
                }
                Change::Open => {
                    tx.execute(
                        "UPDATE books SET opened=(SELECT max(?,max(opened)+0.001) FROM books),progress=coalesce(progress,0) WHERE id=?",
                        params![SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64(), id],
                    )?;
                }
                Change::Position(anchor, shift, progress) => {
                    tx.execute(
                        "UPDATE books SET anchor=?,shift=?,progress=? WHERE id=?",
                        params![anchor, shift, progress, id],
                    )?;
                }
            }
            ensure!(tx.execute("UPDATE volume.books SET (title,anchor,shift,progress,opened)=(SELECT title,anchor,shift,progress,opened FROM main.books WHERE id=? AND digest=?) WHERE digest=?",params![id,b.digest,b.digest])?==1,"Metadata does not match this book.");
            tx.commit()?;
            Ok(())
        })();
        self.db.execute_batch("DETACH volume")?;
        result?;
        match change {
            Change::Open => {
                let top = self.books.iter().map(|b| b.opened).fold(0., f64::max);
                self.books[i].opened = top + 1.;
                self.books[i].progress.get_or_insert(0.);
                self.books.sort_by(|a, b| b.opened.total_cmp(&a.opened));
            }
            Change::Position(_, _, p) => b.progress = Some(p),
            Change::Rename(title) => {
                b.title = title.into();
                let names = Names::new(
                    &self.folder,
                    title,
                    &b.digest,
                    &b.file
                        .as_ref()
                        .and_then(|p| p.extension())
                        .unwrap_or_default()
                        .to_string_lossy(),
                )?;
                if b.dir != names.dir {
                    fs::rename(&b.dir, &names.dir)?;
                    b.dir = names.dir;
                    if let Some(file) = &mut b.file {
                        *file = b.dir.join(file.file_name().context("Missing file name")?);
                    }
                }
                if let Some(file) = &mut b.file {
                    Local::new(file)?;
                    let mut hash = Sha256::new();
                    std::io::copy(&mut fs::File::open(&*file)?, &mut hash)?;
                    ensure!(
                        format!("{:x}", hash.finalize()) == b.digest,
                        "The book file has changed since import."
                    );
                    let target = b.dir.join(names.file);
                    if target != *file {
                        #[cfg(windows)]
                        let available = !target.try_exists()?
                            || fs::canonicalize(&target)? == fs::canonicalize(&*file)?;
                        #[cfg(unix)]
                        let available = {
                            use std::os::unix::fs::MetadataExt;
                            match fs::symlink_metadata(&target) {
                                Ok(other) => {
                                    let current = fs::symlink_metadata(&*file)?;
                                    (current.dev(), current.ino()) == (other.dev(), other.ino())
                                }
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
                                Err(e) => return Err(e.into()),
                            }
                        };
                        ensure!(available, "A different file already uses this name.");
                        fs::rename(&*file, &target)?;
                        *file = target;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn remove(&mut self, id: i64) -> Result<()> {
        let i = self
            .books
            .iter()
            .position(|b| b.id == id)
            .context("Missing book")?;
        let b = &self.books[i];
        Local::new(&self.folder)?;
        Local::new(&b.dir)?;
        ensure!(b.dir.parent() == Some(&self.folder), "Folder moved");
        let meta = b.dir.join("metadata.db");
        Local::new(&meta)?;
        let db = Connection::open_with_flags(&meta, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        ensure!(
            db.query_row("SELECT digest FROM books", [], |r| r.get::<_, String>(0))? == b.digest,
            "Metadata mismatch"
        );
        drop(db);
        let tmp = tempdir_in(&b.dir)?;
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        ensure!(
            tx.execute(
                "DELETE FROM books WHERE id=? AND digest=?",
                params![id, b.digest]
            )? == 1,
            "Book no longer exists"
        );
        let copy = tmp.path().join("copy");
        let backup = tmp.path().join("metadata.db");
        let mut pending = vec![];
        if let Some(file) = &b.file
            && file.try_exists()?
        {
            Local::new(file)?;
            let mut hash = Sha256::new();
            std::io::copy(&mut fs::File::open(file)?, &mut hash)?;
            ensure!(
                file.parent() == Some(&b.dir) && format!("{:x}", hash.finalize()) == b.digest,
                "The book file has changed since import."
            );
            pending.push((file, &copy));
        }
        pending.push((&meta, &backup));
        let mut moved = vec![];
        let result = (|| -> Result<()> {
            for (from, to) in pending {
                fs::rename(from, to)?;
                moved.push((from, to));
            }
            tx.commit()?;
            Ok(())
        })();
        if let Err(err) = result {
            let staged = tmp.keep();
            for (from, to) in moved.into_iter().rev() {
                fs::rename(to, from)?;
            }
            fs::remove_dir(staged)?;
            return Err(err);
        }
        let b = self.books.remove(i);
        let read = self.books.iter().filter(|b| b.progress.is_some());
        let last = read
            .max_by(|a, b| a.opened.total_cmp(&b.opened))
            .map(|b| b.id);
        self.books.sort_by(|a, b| {
            let first = (Some(b.id) == last).cmp(&(Some(a.id) == last));
            first.then(b.opened.total_cmp(&a.opened))
        });
        tmp.close()?;
        if fs::read_dir(&b.dir)?.next().is_none() {
            let _ = fs::remove_dir(b.dir);
        }
        Ok(())
    }
}
