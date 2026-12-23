"""Gets a release ready from the finished builds: python release.py

The versions come from app/build.gradle.kts and desktop/Cargo.toml. Build first:
gradlew assembleRelease, then in desktop/ cargo build --release and makensis installer.nsi.
Files for GitHub land in build/release/. Versions, sizes and checksums are put in README.md, and in site/ where
that folder is here (it isn't in git). Publishes nothing; upload the site's version.json last: phones then offer the update.
"""
import hashlib, json, re, shutil, zipfile
from pathlib import Path

def find(file, pattern): return re.search(pattern, Path(file).read_text("utf8"), re.M)[1]

def put(file, *changes):
    text = Path(file).read_bytes().decode("utf8")
    for pattern, new in changes:
        text, n = re.subn(pattern, new, text)
        assert n, f"{file}: nothing looks like {pattern}"
    Path(file).write_bytes(text.encode("utf8"))

phone, code = find("app/build.gradle.kts", r'versionName = "(.+)"'), find("app/build.gradle.kts", r"versionCode = (\d+)")
pc = find("desktop/Cargo.toml", r'^version = "(.+)"')
out = Path("build/release")
shutil.rmtree(out, ignore_errors=True)
out.mkdir(parents=True)
apk, setup, packed = out / f"kasic-{phone}.apk", out / f"Kasic-{pc}-setup.exe", out / f"Kasic-{pc}-windows.zip"
built, exe = Path("desktop/target") / setup.name, Path("desktop/target/release/kasic-desktop.exe")
assert built.stat().st_mtime >= exe.stat().st_mtime, "The installer is older than the program: run makensis again"
fresh = Path("app/build/outputs/apk/release")
assert json.loads((fresh / "output-metadata.json").read_text())["elements"][0]["versionCode"] == int(code), "The APK is another version: run gradlew assembleRelease again"
shutil.copy(fresh / "app-release.apk", apk)
shutil.copy(built, setup)
with zipfile.ZipFile(packed, "w", zipfile.ZIP_DEFLATED) as z:
    for file, name in [(exe, "Kasic.exe"), (exe.with_name("WebView2Loader.dll"), None), ("LICENSE", "LICENSE.txt")]: z.write(file, name or file.name)

sums = {f: hashlib.sha256(f.read_bytes()).hexdigest() for f in (setup, packed, apk)}
size = lambda f: round(f.stat().st_size / 1e6)
put("README.md", (r"kasic-[\d.]+\.apk", apk.name))
if Path("site").exists():
    put("site/index.html", (r"desktop-v[\d.]+/Kasic-[\d.]+-setup", f"desktop-v{pc}/Kasic-{pc}-setup"), (r"kasic-[\d.]+\.apk", apk.name),
        (r"(<b>Windows</b><span>)v[\d.]+ · \d+ MB", rf"\g<1>v{pc} · {size(setup)} MB"), (r"(<b>Android</b><span>)v[\d.]+ · \d+ MB", rf"\g<1>v{phone} · {size(apk)} MB"),
        (r'(id="sum-win">)\w+', rf"\g<1>{sums[setup]}"), (r'(id="sum-apk">)\w+', rf"\g<1>{sums[apk]}"))
    shutil.copy(apk, "site/public")
    Path("site/public/version.json").write_text(f'{{"code":{code},"name":"{phone}"}}')
for f, s in sums.items(): print(f"{s}  {f.name}")
