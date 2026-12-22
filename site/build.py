#!/usr/bin/env python3
"""Builds the heatlog website, https://hami-k.github.io/heatlog/.

    python site/build.py [--out DIR] [--releases FILE]

Release and download pages come from the GitHub Releases API at build time,
with GITHUB_TOKEN when it is set, so visitors' browsers never call GitHub.
Docs pages come from docs/*.md, which stay the only copy of that text.
"""
import argparse
import datetime as dt
import hashlib
import html
import json
import os
import re
import shutil
import subprocess
import urllib.request
from pathlib import Path

from markdown_it import MarkdownIt
from mdit_py_plugins.anchors import anchors_plugin

ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "site"
REPO = "Hami-K/heatlog"
GH = f"https://github.com/{REPO}"
BASE = "/heatlog/"

DOC_GROUPS = [
    ("Sensors", ["graphics-cards", "cpu-temperature", "driver-safety"]),
    ("Using heatlog", ["library", "optimise", "causes-and-privacy", "configuration", "updates", "roadmap"]),
    ("Under the hood", ["security", "overhead", "how-it-works"]),
]
# Kept out of git (.git/info/exclude), so never published.
PRIVATE_DOCS = {"overlay-plan"}
# Each doc's line on the docs index. Here rather than in docs/, so it can
# change without waiting for a release.
DOC_SUMMARIES = {
    "library": "How heatlog finds your games, and the per-game Windows settings it can change.",
    "optimise": "The Windows settings heatlog can change for games, and how each one goes back.",
    "graphics-cards": "What heatlog reads from NVIDIA, AMD and Intel graphics.",
    "cpu-temperature": "Why Windows hides CPU temperature, and the three ways heatlog can read it.",
    "driver-safety": "How heatlog checks the PawnIO driver before it trusts it.",
    "causes-and-privacy": "How reports explain a slowdown, and what they note about other programs.",
    "configuration": "Where settings and recordings are kept, and what each setting does.",
    "updates": "How heatlog finds, checks and installs a new release.",
    "roadmap": "Ideas for later versions, none of them promised yet.",
    "security": "What heatlog reads, downloads and starts, and how each is kept safe.",
    "overhead": "How much processor, memory and disk heatlog itself uses.",
    "how-it-works": "Where each reading comes from, and how to build heatlog yourself.",
}
# The docs pages come from this release's tag, not from main, so the site
# never describes a feature before it is released. Set in main().
DOCS_TAG = None

# Changes whenever the CSS or JS does, so browsers never keep an old copy.
ASSET_V = hashlib.sha256(b"".join(
    (SITE / "static" / f).read_bytes() for f in ["style.css", "theme.js", "site.js"])).hexdigest()[:10]

CSP = ("default-src 'self'; img-src 'self'; style-src 'self'; font-src 'self'; "
       "script-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'")

ICONS = {  # lucide, 24px grid, drawn at 16 or 18 with a 1.5 stroke
    "sun": '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/>',
    "moon": '<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/>',
    "menu": '<path d="M4 6h16M4 12h16M4 18h16"/>',
    "download": '<path d="M12 15V3M7 10l5 5 5-5M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>',
    "github": '<path d="M15 22v-4a4.8 4.8 0 0 0-1-3.5c3 0 6-2 6-5.5.08-1.25-.27-2.48-1-3.5.28-1.15.28-2.35 0-3.5 0 0-1 0-3 1.5-2.64-.5-5.36-.5-8 0C6 2 5 2 5 2c-.3 1.15-.3 2.35 0 3.5A5.4 5.4 0 0 0 4 9c0 3.5 3 5.5 6 5.5-.39.49-.68 1.05-.85 1.65-.17.6-.22 1.23-.15 1.85v4"/><path d="M9 18c-4.51 2-5-2-7-2"/>',
    "search": '<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/>',
    "copy": '<rect x="9" y="9" width="12" height="12" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>',
    "arrow": '<path d="M5 12h14M13 6l6 6-6 6"/>',
}


def icon(name, size=16):
    return (f'<svg class="icon" width="{size}" height="{size}" viewBox="0 0 24 24" fill="none" '
            f'stroke="currentColor" stroke-width="1.5" stroke-linecap="round" '
            f'stroke-linejoin="round" aria-hidden="true">{ICONS[name]}</svg>')


esc = html.escape


def ro(text):
    """The signature: every figure is a small mono readout."""
    return f'<span class="ro">{esc(str(text))}</span>'


# ---------------------------------------------------------------- data


def github(url):
    req = urllib.request.Request(url, headers={
        "Accept": "application/vnd.github+json", "User-Agent": "heatlog-site-build"})
    if os.environ.get("GITHUB_TOKEN"):
        req.add_header("Authorization", f"Bearer {os.environ['GITHUB_TOKEN']}")
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def load_releases(path):
    if path:
        rel = json.loads(Path(path).read_text(encoding="utf-8"))
    else:
        rel, page = [], 1
        while True:
            batch = github(f"https://api.github.com/repos/{REPO}/releases?per_page=100&page={page}")
            rel += batch
            if len(batch) < 100:
                break
            page += 1
    rel = [r for r in rel if not r["draft"]]
    rel.sort(key=lambda r: r["published_at"], reverse=True)
    return rel


def version(r):
    return r["tag_name"].lstrip("v")


def date(r):
    d = dt.datetime.fromisoformat(r["published_at"].replace("Z", "+00:00"))
    return f"{d.day} {d:%b %Y}"


def mb(size):
    return f"{size / 1e6:.1f} MB"


def asset(r, name):
    return next((a for a in r["assets"] if a["name"] == name), None)


def release_notes(body):
    # Lines about the files "below" or "here" only fit GitHub's own release page.
    body = re.sub(r"^(Download heatlog-setup\.exe below|SHA256SUMS\.txt lists the checksum of every file here)[^\n]*\n*",
                  "", (body or "").replace("\ufeff", ""), flags=re.M)
    return md(re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", doc_link, body))


# ------------------------------------------------------------- markdown


# CommonMark with GitHub's tables, so pages read as they do on GitHub.
MD = MarkdownIt("commonmark").enable(["table", "strikethrough"]).use(anchors_plugin, min_level=2, max_level=3)


def md(text):
    out = MD.render(text)
    # Tables wrapped so wide ones scroll on phones instead of the page.
    return out.replace("<table>", '<div class="table"><table>').replace("</table>", "</table></div>")


def doc_link(m):
    label, target = m.group(1), m.group(2)
    blob = re.match(rf"https://github\.com/{REPO}/blob/main/docs/([\w-]+)\.md(#.*)?$", target)
    local = re.match(r"([\w-]+)\.md(#.*)?$", target)
    hit = blob or local
    if hit and hit.group(1) not in PRIVATE_DOCS:
        target = f"{BASE}docs/{hit.group(1)}/{hit.group(2) or ''}"
    elif target.startswith("../"):
        target = f"{GH}/blob/main/{target[3:]}"
    return f"[{label}]({target})"


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True,
                          text=True, encoding="utf-8").stdout


def fetch_tag(tag):
    """The Pages checkout is shallow and has no tags: fetch just this one."""
    if subprocess.run(["git", "rev-parse", "-q", "--verify", f"refs/tags/{tag}"], cwd=ROOT,
                      capture_output=True).returncode:
        git("fetch", "-q", "--depth=1", "--no-tags", "origin", f"refs/tags/{tag}:refs/tags/{tag}")


def read_doc(slug):
    text = git("show", f"{DOCS_TAG}:docs/{slug}.md").replace("\ufeff", "")
    text = re.sub(r"^\[Back to the README\]\(\.\./README\.md\)\s*\n", "", text, flags=re.M)
    title = re.match(r"#\s+(.+)", text).group(1).strip()
    text = re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", doc_link, text)
    body = md(text)
    intro = re.sub(r"<[^>]+>", "", re.search(r"<p>(.*?)</p>", body, re.S).group(1))
    return title, body, DOC_SUMMARIES.get(slug) or " ".join(intro.split())


def tracked_docs():
    """The docs in the release, not in main."""
    files = git("ls-tree", "--name-only", f"{DOCS_TAG}:docs").split()
    return {Path(f).stem for f in files if f.endswith(".md")} - PRIVATE_DOCS


# --------------------------------------------------------------- layout

NAV = [("Download", "download/"), ("Releases", "releases/"), ("Docs", "docs/")]


def page(path, title, body, *, section="", desc=""):
    """Writes one page. path is relative to the site root, like 'docs/x/'."""
    full_title = "heatlog" if not title else f"{title} · heatlog"
    desc = desc or ("heatlog records your PC's temperatures, speeds and FPS while you "
                    "game, then tells you in plain words why it slowed down.")
    links = "".join(
        f'<a href="{BASE}{href}"{" aria-current=page" if section == href else ""}>{name}</a>'
        for name, href in NAV)
    gh_link = f'<a href="{GH}" class="gh">{icon("github")}<span>GitHub</span></a>'
    doc = f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="{CSP}">
<meta name="referrer" content="no-referrer">
<title>{esc(full_title)}</title>
<meta name="description" content="{esc(desc)}">
<meta name="color-scheme" content="light dark">
<link rel="icon" href="{BASE}icon.png">
<link rel="stylesheet" href="{BASE}style.css?v={ASSET_V}">
<script src="{BASE}theme.js?v={ASSET_V}"></script>
<script src="{BASE}site.js?v={ASSET_V}" defer></script>
</head>
<body>
<a class="skip" href="#main">Skip to content</a>
<header class="top">
  <div class="bar">
    <a class="brand" href="{BASE}" aria-label="heatlog, home">
      <img class="only-dark" src="{BASE}logo-dark.svg" alt="" width="104" height="29">
      <img class="only-light" src="{BASE}logo-light.svg" alt="" width="104" height="29">
    </a>
    <nav class="links" aria-label="Main">{links}{gh_link}</nav>
    <button class="theme" type="button" aria-label="Switch between light and dark">
      <span class="only-dark">{icon("sun", 18)}</span><span class="only-light">{icon("moon", 18)}</span>
    </button>
    <details class="menu">
      <summary aria-label="Menu">{icon("menu", 18)}</summary>
      <nav aria-label="Main">{links}{gh_link}</nav>
    </details>
  </div>
</header>
<main id="main">
{body}
</main>
<footer class="foot">
  <div class="foot-in">
    <p class="made">heatlog was written with an AI assistant (Claude) doing most of the
    typing, directed, reviewed and tested by me. This site was built the same way.
    <a href="{BASE}docs/how-it-works/#how-this-was-built">How this was built</a></p>
    <nav class="foot-links" aria-label="Footer">
      <a href="{GH}">GitHub</a>
      <a href="{GH}/blob/main/LICENSE">MIT licence</a>
      <a href="{BASE}privacy/">Privacy</a>
    </nav>
  </div>
</footer>
</body>
</html>
"""
    assert "style=" not in doc, f"{path}: inline style would be blocked by the CSP"
    target = OUT / path / "index.html" if not path.endswith(".html") else OUT / path
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(doc, encoding="utf-8", newline="\n")


# ---------------------------------------------------------------- pages


def download_files(r, primary=True):
    """primary: r is the current full release, so its links ask GitHub for
    the latest full release by name. They then fetch a new release the moment
    it is published, before this site is rebuilt. GitHub's latest is never a
    pre-release."""
    def link(a):
        return f"{GH}/releases/latest/download/{a['name']}" if primary else a["browser_download_url"]

    setup = asset(r, "heatlog-setup.exe")
    # From v0.6.0 the app comes only with the installer (its heatlog.exe is
    # for the in-app updater). v0.6.0's command line was heatlog-cli.exe;
    # later releases keep only a placeholder of that name for v0.6.0's
    # updater, which is not offered as a download.
    cli = asset(r, "heatlog-cli.exe")
    if cli:
        pairs = [(cli, "The command line tool")] if version(r).startswith("0.6.0") else []
    else:
        pairs = [(asset(r, "heatlog-gui.exe"), "The app on its own, no install"),
                 (asset(r, "heatlog.exe"), "The command line tool")]
    rows = [(a, label) for a, label in pairs if a]
    sums = asset(r, "SHA256SUMS.txt")
    main = ""
    if setup:
        main = f"""<div class="dl-main">
  <a class="btn btn-primary btn-lg" href="{esc(link(setup))}">{icon("download", 18)}Download heatlog-setup.exe</a>
  <p class="meta">{ro("v" + version(r))} {ro(mb(setup['size']))} {ro(date(r))}</p>
  <p class="note">{SMARTSCREEN}</p>
</div>"""
    others = "".join(
        f'<li><a href="{esc(link(a))}">{esc(a["name"])}</a>'
        f'<span class="what">{label}</span>{ro(mb(a["size"]))}</li>' for a, label in rows)
    hashes = "".join(
        f'<tr><th scope="row">{esc(a["name"])}</th><td><code class="hash">{esc(a["digest"].split(":", 1)[1])}</code></td></tr>'
        for a in r["assets"] if a.get("digest", "").startswith("sha256:") and a["name"] != "SHA256SUMS.txt")
    sums_link = f'<a href="{esc(link(sums))}">SHA256SUMS.txt</a>' if sums else "SHA256SUMS.txt"
    return f"""{main}
<section class="block">
  <h2>Portable copies</h2>
  <ul class="files">{others}</ul>
</section>
<section class="block">
  <h2>Check a download</h2>
  <p>Each release lists the SHA-256 of every file in {sums_link}. In PowerShell, in the folder
  you downloaded to, this prints a file's hash to compare against the list:</p>
  <div class="cmd"><code>(Get-FileHash .\\heatlog-setup.exe -Algorithm SHA256).Hash</code>
  <button class="copy" type="button" aria-label="Copy the command">{icon("copy")}</button></div>
  <div class="table"><table class="hashes"><tbody>{hashes}</tbody></table></div>
</section>"""


SMARTSCREEN = ("Windows SmartScreen may warn that the publisher is unknown, because the installer "
               "is not code-signed. Choose “More info” then “Run anyway” if you are happy to.")


def build_download(stable, beta):
    reqs = f"""<section class="block">
  <h2>What it needs</h2>
  <ul class="plain">
    <li>Windows 10 or 11, 64-bit</li>
    <li>The installer sets heatlog up for your user account only, with no admin prompt,
    and heatlog updates itself from inside the app afterwards</li>
    <li>Two readings need heatlog to run as administrator: <strong>CPU temperature</strong>
    and <strong>FPS</strong>. Settings can restart it that way, and heatlog never elevates on
    its own. Everything else works without it.
    <a href="{BASE}docs/cpu-temperature/">CPU temperature and fans</a></li>
  </ul>
</section>"""
    page("download/", "Download", f"""<div class="wrap narrow rise">
<p class="kicker"><a href="{BASE}download/beta/">Looking for the pre-release?</a></p>
<h1>Download heatlog</h1>
<p class="lede">The latest release, {ro("v" + version(stable))}, for Windows 10 and 11.</p>
{download_files(stable)}
{reqs}
</div>""", section="download/", desc=f"Download heatlog {version(stable)} for Windows 10 and 11.")

    if beta and beta["published_at"] > stable["published_at"]:
        body = f"""<p class="warn">Pre-releases are published for early testing and have had less use than
a full release. For everyday use, take <a href="{BASE}download/">{ro("v" + version(stable))}</a>.</p>
{download_files(beta, primary=False)}
<section class="block"><h2>What changed</h2><div class="prose">{release_notes(beta['body'])}</div></section>"""
    else:
        newest = f' The newest one, {ro("v" + version(beta))}, came before it.' if beta else ""
        body = f"""<p class="warn">There is no pre-release newer than the current release,
{ro("v" + version(stable))}, so that is the one to take.{newest}</p>
<p><a class="btn btn-primary" href="{BASE}download/">{icon("download", 18)}Download {ro("v" + version(stable))}</a></p>"""
    page("download/beta/", "Pre-release", f"""<div class="wrap narrow rise">
<p class="kicker"><a href="{BASE}download/">Back to the current release</a></p>
<h1>Pre-release</h1>
{body}
{reqs}
</div>""", section="download/", desc="The latest heatlog pre-release, less tested than a full release.")


def release_entry(r, betas=(), prev=None):
    folded = ""
    if betas:
        inner = "".join(f"""<details class="beta"><summary>{ro("v" + version(b))} {ro(date(b))}</summary>
<div class="prose">{release_notes(b['body'])}</div></details>""" for b in betas)
        folded = f'<div class="betas"><h3>Tested first in {len(betas)} pre-release{"s" * (len(betas) > 1)}</h3>{inner}</div>'
    log = (f'<a href="{GH}/compare/{prev["tag_name"]}...{r["tag_name"]}">Full changelog on GitHub</a>'
           if prev else f'<a href="{esc(r["html_url"])}">On GitHub</a>')
    tag = esc(r["tag_name"])
    return f"""<article class="rel" id="{tag}">
  <header class="rel-head"><h2><a href="#{tag}">{ro("v" + version(r))}</a></h2>{ro(date(r))}</header>
  <div class="prose">{release_notes(r['body'])}</div>
  {folded}
  <p class="rel-links">{log}</p>
</article>"""


def build_releases(rel):
    stables = [r for r in rel if not r["prerelease"]]
    pres = [r for r in rel if r["prerelease"]]
    entries = []
    for i, r in enumerate(stables):
        betas = [b for b in pres if b["tag_name"].startswith(r["tag_name"] + "-")]
        prev = stables[i + 1] if i + 1 < len(stables) else None
        entries.append(release_entry(r, betas, prev))
    page("releases/", "Releases", f"""<div class="wrap narrow rise">
<p class="kicker"><a href="{BASE}releases/beta/">Pre-releases</a></p>
<h1>Releases</h1>
<p class="lede">Every full release, newest first. Pre-releases that led up to one are folded into it.</p>
{"".join(entries)}
</div>""", section="releases/", desc="Every heatlog release and what changed.")
    page("releases/beta/", "Pre-releases", f"""<div class="wrap narrow rise">
<p class="kicker"><a href="{BASE}releases/">Full releases</a></p>
<h1>Pre-releases</h1>
<p class="lede">Published for early testing, with less use behind them than a full release.</p>
{"".join(release_entry(r) for r in pres)}
</div>""", section="releases/", desc="Every heatlog pre-release.")


def build_docs():
    released = tracked_docs()
    # A doc added on main is listed ahead of time and shows once released.
    shown = [(g, [s for s in slugs if s in released]) for g, slugs in DOC_GROUPS]
    listed = [s for _, slugs in shown for s in slugs]
    missing = released - set(listed)
    assert not missing, f"DOC_GROUPS lacks docs released in {DOCS_TAG}: {missing}"
    docs = {s: read_doc(s) for s in listed}
    index = []

    def sidebar(current):
        groups = "".join(
            f'<div class="side-group"><h2>{g}</h2><ul>' + "".join(
                f'<li><a href="{BASE}docs/{s}/"{" aria-current=page" if s == current else ""}>{esc(docs[s][0])}</a></li>'
                for s in slugs) + "</ul></div>" for g, slugs in shown)
        return f"""<aside class="side">
  <div class="search" role="search">
    <label class="search-box">{icon("search")}<span class="sr">Search the docs</span>
      <input type="search" placeholder="Search" autocomplete="off" data-index="{BASE}search.json"></label>
    <ol class="results" hidden></ol>
  </div>
  <nav aria-label="Docs">{groups}</nav>
</aside>"""

    for s in listed:
        title, body, intro = docs[s]
        page(f"docs/{s}/", title, f"""<div class="docs rise">{sidebar(s)}
<article class="prose doc">{body}
<p class="doc-src"><a href="{GH}/blob/main/docs/{s}.md">This page on GitHub</a></p></article></div>""",
             section="docs/", desc=intro)
        text = " ".join(re.sub(r"<[^>]+>", " ", html.unescape(body)).split())
        index.append({"t": title, "u": f"{BASE}docs/{s}/", "x": text})

    cards = "".join(
        f'<section class="doc-group"><h2>{g}</h2>' + "".join(
            f'<a class="doc-card" href="{BASE}docs/{s}/"><h3>{esc(docs[s][0])}</h3><p>{esc(docs[s][2])}</p></a>'
            for s in slugs) + "</section>" for g, slugs in shown)
    page("docs/", "Docs", f"""<div class="docs rise">{sidebar(None)}
<div class="doc-home"><h1>Docs</h1>{cards}</div></div>""", section="docs/",
         desc="How heatlog reads your sensors, what it stores, and how it keeps itself safe.")
    (OUT / "search.json").write_text(json.dumps(index, ensure_ascii=False), encoding="utf-8")


def build_home(stable):
    setup = asset(stable, "heatlog-setup.exe")
    dl_meta = f'{ro("v" + version(stable))} {ro(mb(setup["size"]))} <span>Windows 10 and 11</span>' if setup else ""
    # On phones a tap opens a screenshot full size; see a.zoom in the CSS.
    shot = lambda theme: (f'<a class="zoom only-{theme}" href="{BASE}img/overview-{theme}.png"><img src="{BASE}img/overview-{theme}.png" width="1920" height="1180" '  # noqa: E731
                          f'loading="lazy" alt="heatlog\'s Overview page, live: CPU and GPU temperature with the headroom left before each slows down, '
                          f'and cards for usage, speed, memory and GPU power"></a>')
    chart = lambda theme: (f'<a class="zoom only-{theme}" href="{BASE}img/report-chart-{theme}.png"><img src="{BASE}img/report-chart-{theme}.png" width="1416" height="528" '  # noqa: E731
                           'loading="lazy" alt="heatlog\'s GPU temperature chart for a 44-minute session: it climbs to '
                           'about 85 °C in five minutes, steps up past the dashed heat limit at 17 minutes, and eight '
                           'numbered bands mark where the GPU slowed itself down"></a>')
    page("", "", f"""<section class="hero wrap">
  <div class="hero-text rise">
    <h1>Know why your game slowed down</h1>
    <p class="lede">heatlog records your PC's temperatures, speeds and FPS while you game,
    then tells you in plain words why it slowed down.</p>
    <div class="actions">
      <a class="btn btn-primary btn-lg" href="{BASE}download/">{icon("download", 18)}Download</a>
      <a class="btn btn-lg" href="{BASE}docs/">Read the docs</a>
    </div>
    <p class="meta">{dl_meta}</p>
  </div>
  <figure class="shot rise">{shot("dark")}{shot("light")}</figure>
</section>

<section class="wrap feats">
  <div class="feat"><h2>Watches while you play</h2><p>CPU and GPU temperatures, clocks, power,
  fans, memory and frame rate, on NVIDIA, Intel and AMD, laptop or desktop.</p></div>
  <div class="feat"><h2>Explains every slowdown in plain words</h2><p>The GPU hit its heat limit,
  the fans were already flat out, the laptop was on battery, Windows Update was busy, and what
  the frame rate did meanwhile.</p></div>
  <div class="feat"><h2>Stays out of the game</h2><p>Designed to stay out of anti-cheat's way:
  it reads sensors and Windows' own frame events, never touches the game's process and draws
  no overlay.</p></div>
</section>

<section class="wrap trace-sec">
  <div class="trace-head">
    <h2>Every slowdown, marked</h2>
    <p>From heatlog's report on a 44-minute session. Each numbered band is a moment the GPU
    slowed itself down at its heat limit; the report lists them all, with what the frame rate
    did meanwhile.</p>
    <p class="note">A sample session, generated to match a real i7-13700HX and RTX 4060 laptop,
    so every feature shows at once.</p>
  </div>
  <figure class="chart-shot">{chart("dark")}{chart("light")}</figure>
</section>

<section class="wrap"><div class="get">
  <div>
    <h2>Get heatlog</h2>
    <p class="note">{SMARTSCREEN}</p>
  </div>
  <div class="get-actions">
    <a class="btn btn-primary btn-lg" href="{BASE}download/">{icon("download", 18)}Download</a>
    <p class="meta">{dl_meta}</p>
    <p class="get-links"><a href="{BASE}docs/">Docs</a><a href="{GH}">GitHub</a></p>
  </div>
</div></section>""")


def build_privacy():
    page("privacy/", "Privacy", f"""<div class="wrap narrow rise prose">
<h1>Privacy</h1>
<h2>This site</h2>
<p>No cookies, no analytics, no tracking, and nothing loaded from other sites: the fonts, styles and
scripts all come from here. The pages are hosted by GitHub Pages, which, like any web host, sees
the requests your browser makes; <a href="https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement">GitHub's privacy statement</a>
covers that.</p>
<h2>The app</h2>
<p>Recordings, reports and settings stay on your PC. heatlog has no account, no telemetry and no
crash reporting. It goes online only for these, and each request carries nothing but the request
itself:</p>
<ul>
<li><strong>Update checks</strong> ask GitHub on start-up whether a newer release exists. A checkbox
in Settings turns them off. <a href="{BASE}docs/updates/">Updates</a></li>
<li><strong>The driver safety check</strong>, while heatlog reads CPU temperature through PawnIO,
asks GitHub and the US National Vulnerability Database at most once a day whether that driver is
still safe. <a href="{BASE}docs/driver-safety/">Is that driver still safe?</a></li>
<li><strong>First-time downloads</strong> from GitHub: Intel's PresentMon for FPS, and PawnIO's
modules for CPU temperature, each checked against a fixed checksum.</li>
<li><strong>Installing a helper</strong> such as PawnIO or LibreHardwareMonitor, when you click the
button for it, goes through Windows' own winget.</li>
</ul>
<p>What heatlog notes about other programs while you play, and why, is in
<a href="{BASE}docs/causes-and-privacy/">Possible causes, and your privacy</a>.</p>
</div>""", desc="The heatlog site has no tracking; the app only goes online for updates and safety checks.")


def build_404():
    page("404.html", "Not found", f"""<div class="wrap narrow rise">
<h1>Nothing here</h1>
<p class="lede">That page does not exist, or has moved. Try the <a href="{BASE}">home page</a>,
the <a href="{BASE}docs/">docs</a> or the <a href="{BASE}releases/">releases</a>.</p>
</div>""")


def copy_static():
    shutil.copytree(SITE / "static", OUT, dirs_exist_ok=True)
    (OUT / "fonts").mkdir(exist_ok=True)
    for f in ["Inter-400", "Inter-500", "Inter-600", "SpaceGrotesk-500", "SpaceGrotesk-600", "JetBrainsMono-500"]:
        shutil.copy(ROOT / "assets" / "fonts" / f"{f}.ttf", OUT / "fonts")
    (OUT / "img").mkdir(exist_ok=True)
    for f in ["overview-dark.png", "overview-light.png"]:
        shutil.copy(ROOT / "docs" / f, OUT / "img")
    shutil.copy(ROOT / "docs" / "logo-dark.svg", OUT)
    shutil.copy(ROOT / "docs" / "logo-light.svg", OUT)
    shutil.copy(ROOT / "assets" / "icon.png", OUT)
    (OUT / ".nojekyll").write_text("")


def main():
    global OUT, DOCS_TAG
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(SITE / "_out"))
    ap.add_argument("--releases", help="a saved copy of the releases API answer, for offline builds")
    a = ap.parse_args()
    OUT = Path(a.out)
    if OUT.exists():
        shutil.rmtree(OUT)
    OUT.mkdir(parents=True)

    rel = load_releases(a.releases)
    stable = next(r for r in rel if not r["prerelease"])
    beta = next((r for r in rel if r["prerelease"]), None)
    DOCS_TAG = stable["tag_name"]
    fetch_tag(DOCS_TAG)
    copy_static()
    build_home(stable)
    build_download(stable, beta)
    build_releases(rel)
    build_docs()
    build_privacy()
    build_404()
    print(f"built {sum(1 for _ in OUT.rglob('*.html'))} pages into {OUT}, latest v{version(stable)}")


if __name__ == "__main__":
    main()
