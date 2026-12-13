"""Check local skill links and README destinations after mkdocs build --strict."""

from functools import cache
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit

import markdown

root = Path(__file__).resolve().parents[2]


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids = set()
        self.links = []

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if "id" in attrs:
            self.ids.add(attrs["id"])
        if tag == "a" and "href" in attrs:
            self.links.append(attrs["href"])


@cache
def document(path):
    parser = Links()
    text = path.read_text(encoding="utf-8")
    if path.suffix == ".md":
        text = markdown.markdown(text, extensions=["toc", "fenced_code", "tables"])
    parser.feed(text)
    parser.close()
    return parser


errors = []
for source in [root / "README.md", *(root / ".agents/skills").glob("*/*.md")]:
    for link in document(source).links:
        url = urlsplit(link)
        if link.startswith("https://trendyol.github.io/stove/"):
            if url.path.startswith("/stove/dashboard-demo/"):
                continue  # Built separately by the SPA workflow step.
            target = root / "site" / unquote(url.path.removeprefix("/stove/"))
            if url.path.endswith("/"):
                target /= "index.html"
        elif url.scheme or url.netloc:
            continue
        else:
            target = source.parent / unquote(url.path) if url.path else source
        if not target.exists() or (url.fragment and unquote(url.fragment) not in document(target).ids):
            errors.append(f"{source.relative_to(root)} -> {link}")

if errors:
    raise SystemExit("\n".join(errors))
