#!/usr/bin/env python3
"""Builds docs/*.md into website/docs/*.html: one page per file, with a shared sidebar."""
import html
import pathlib
import re

import markdown

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC = ROOT / "docs"
OUT = ROOT / "website" / "docs"

STYLE = """
:root{color-scheme:light dark;--bg:light-dark(#fff,#0c0b0a);--ink:light-dark(#16130f,#f4f1ec);--soft:light-dark(#5d5750,#a39c93);--line:light-dark(#e9e5e0,#2a2622);--tint:light-dark(#faf8f6,#15130f);--acc:#ea5420;--acc-ink:light-dark(#c2410c,#ff7a45)}
:root[data-theme=light]{color-scheme:light}:root[data-theme=dark]{color-scheme:dark}
*{box-sizing:border-box;min-width:0}
body{margin:0;background:var(--bg);color:var(--ink);font:16px/1.65 "Instrument Sans",system-ui,sans-serif;overflow-x:clip}
a{color:var(--acc-ink)}
header{position:sticky;top:0;z-index:2;display:flex;gap:20px;align-items:center;padding:14px max(4vw,16px);border-bottom:1px solid var(--line);background:color-mix(in srgb,var(--bg) 94%,transparent);backdrop-filter:blur(8px)}
header a{color:var(--ink);text-decoration:none}
.logo{font-weight:700;font-size:19px;display:flex;gap:9px;align-items:center}
.layout{display:grid;grid-template-columns:250px minmax(0,1fr);max-width:1240px;margin:0 auto}
nav{position:sticky;top:61px;align-self:start;max-height:calc(100vh - 61px);overflow:auto;padding:24px 16px 40px max(4vw,16px);border-right:1px solid var(--line)}
nav a{display:block;padding:6px 10px;border-radius:6px;color:var(--soft);text-decoration:none;font-size:15px}
nav a:hover{color:var(--ink);background:var(--tint)}
nav a.on{color:var(--ink);background:var(--tint);font-weight:600;box-shadow:inset 3px 0 0 var(--acc)}
main{padding:32px max(4vw,16px) 80px;max-width:860px}
h1{font-size:clamp(32px,4vw,44px);line-height:1.1;letter-spacing:-.03em;margin:0 0 20px}
h2{font-size:24px;letter-spacing:-.02em;margin:40px 0 12px;padding-top:12px;border-top:1px solid var(--line)}
h3{font-size:18px;margin:28px 0 8px}
code{font:14px "JetBrains Mono",monospace;background:var(--tint);border:1px solid var(--line);border-radius:4px;padding:1px 5px;overflow-wrap:anywhere}
pre{background:#14110e;color:#ece6de;border-radius:10px;padding:16px 18px;overflow-x:auto;font-size:14px;line-height:1.6}
pre code{background:none;border:0;padding:0;color:inherit;overflow-wrap:normal}
.table{overflow-x:auto}
table{border-collapse:collapse;width:100%;font-size:15px;margin:12px 0}
th,td{text-align:left;padding:8px 10px;border-bottom:1px solid var(--line);vertical-align:top}
th{font-weight:600}
.pager{display:flex;justify-content:space-between;gap:16px;margin-top:48px;padding-top:20px;border-top:1px solid var(--line)}
.pager a{text-decoration:none;font-weight:600}
@media(max-width:820px){.layout{grid-template-columns:minmax(0,1fr)}nav{position:static;max-height:none;border-right:0;border-bottom:1px solid var(--line);display:flex;flex-wrap:wrap;gap:4px;padding:12px 16px}nav a{padding:4px 8px;font-size:14px}}
"""

LOGO = '<svg width="26" height="26" viewBox="0 0 32 32" aria-hidden="true"><rect width="32" height="32" rx="8" fill="#ea5420"/><path d="M9 23V9h7.2c3.2 0 5 1.7 5 4.3 0 2-1.1 3.4-3 3.9L22.6 23h-3.7l-3.9-5.5h-2.6V23zm3.4-8.3h3.6c1.3 0 2-.6 2-1.6s-.7-1.6-2-1.6h-3.6z" fill="#fff"/></svg>'


def slug(path):
    return re.sub(r"^\d+-", "", path.stem)


def main():
    pages = sorted(SRC.glob("*.md"))
    OUT.mkdir(parents=True, exist_ok=True)
    titles = [(slug(p), p.read_text().splitlines()[0].lstrip("# ").strip()) for p in pages]
    for i, page in enumerate(pages):
        body = markdown.markdown(page.read_text(), extensions=["fenced_code", "tables"])
        body = body.replace("<table>", '<div class="table"><table>').replace("</table>", "</table></div>")
        name, title = titles[i]
        nav = "".join(
            f'<a href="{s}.html"{" class=on" if s == name else ""}>{html.escape(t)}</a>' for s, t in titles
        )
        prev = f'<a href="{titles[i-1][0]}.html">← {html.escape(titles[i-1][1])}</a>' if i > 0 else "<span></span>"
        nxt = f'<a href="{titles[i+1][0]}.html">{html.escape(titles[i+1][1])} →</a>' if i + 1 < len(titles) else ""
        (OUT / f"{name}.html").write_text(f"""<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(title)} · Rustvel docs</title>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Instrument+Sans:wght@400;600;700&family=JetBrains+Mono&display=swap">
<style>{STYLE}</style>
<header><a class="logo" href="../index.html">{LOGO}Rustvel</a><a href="installation.html">Docs</a><a href="https://github.com/hostfog/rustvel">GitHub</a></header>
<div class="layout"><nav>{nav}</nav><main>{body}<div class="pager">{prev}{nxt}</div></main></div>
</html>
""")
    print(f"built {len(pages)} pages into {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
