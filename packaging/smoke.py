from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time
import zipfile

exe = Path(sys.argv[1]).resolve()
screens = Path("target/screenshots")
screens.mkdir(parents=True, exist_ok=True)

with tempfile.TemporaryDirectory() as folder:
    home = Path(folder)
    (home / "smoke").touch()
    library = home / "library"
    library.mkdir()
    for phase in ["setup", "reader", "shelf"]:
        if phase == "reader":
            body = "<p>The quiet garden was full of flowers and trees in the morning.</p>" * 100
            (home / "trial.fb2").write_text(
                "<FictionBook><description><title-info><book-title>Quiet Garden</book-title>"
                "</title-info></description><body><section>" + body + "</section></body></FictionBook>"
            )
            with zipfile.ZipFile(home / "trial.epub", "w") as archive:
                archive.writestr("META-INF/container.xml", '<container><rootfile full-path="book.opf"/></container>')
                archive.writestr("book.opf", '<package><dc:title>Morning</dc:title><manifest><item id="a" href="a.xhtml"/></manifest><spine><itemref idref="a"/></spine></package>')
                archive.writestr("a.xhtml", "<html><body><p>Morning in the garden.</p></body></html>")
            (home / "probe").write_text("0.5")
        if phase == "shelf":
            (home / "trial.fb2").rename(home / "original.fb2")
        process = subprocess.Popen([exe, home])
        try:
            for marker in (["opened", "done"] if phase == "reader" else ["done"]):
                if marker == "done":
                    time.sleep(1.2)
                    (home / "capture").touch()
                for _ in range(300):
                    if process.poll() is not None:
                        raise RuntimeError(f"{phase} exited before {marker}")
                    if (home / marker).exists():
                        break
                    time.sleep(0.05)
                else:
                    raise TimeoutError(f"{phase} failed to reach {marker}")
            image = (home / "screen.png").read_bytes()
            assert image.startswith(b"\x89PNG") and len(image) > 5000
            (screens / (phase + ".png")).write_bytes(image)
            if phase == "setup":
                subprocess.run([exe, home], check=True, timeout=10)
                assert process.poll() is None and not (home / "library.txt").exists()
            (home / "stop").touch()
            assert process.wait(timeout=10) == 0
            (home / "stop").unlink()
            (home / "done").unlink()
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
        if phase != "setup":
            db = sqlite3.connect((library / "library.db").as_uri() + "?mode=ro", uri=True)
            try:
                assert db.execute("SELECT title FROM books ORDER BY id").fetchall() == [("Quiet Garden",), ("Morning",)]
                assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
            finally:
                db.close()
            assert len(list(library.glob("*/metadata.db"))) == 2
    assert len({(screens / (p + ".png")).read_bytes() for p in ["setup", "reader", "shelf"]}) == 3
    print("Setup, second launch, duplicate imports, reader and library restart passed.")
