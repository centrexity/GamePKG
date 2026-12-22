"""Render repository documentation as standalone static HTML pages.

Requires Python-Markdown (Debian/Ubuntu package: python3-markdown).
Run from any directory: python3 tools/render_site_docs.py
"""
from pathlib import Path
import html
import re
import markdown

ROOT = Path(__file__).resolve().parents[1]
GUIDE = (ROOT / 'html/guide/index.html').read_text()
TEMPLATE = GUIDE.split('<body>')[0]
HEADER = re.search(r'<header class="site-header">.*?</header>', GUIDE, re.S).group(0)
PAGES = [
    ('docs/DEVELOPING_GAMES.md', 'html/guide/developers.html', 'Developer instructions',
     'Create GamePKG games with dependency-free source, portable input, scoped APIs, and verified local builds.', 'index.html'),
    ('html/guide/security.md', 'html/guide/security.html', 'Security model',
     'How GamePKG verifies source packages, isolates compilation, and limits running games.',
     'index.html'),
    ('html/spec/index.md', 'html/spec/index.html', 'Format specification',
     'GamePKG package signatures, runtime profiles, limits, catalogs, and portable stores.',
     '../guide/index.html'),
]
for source, destination, title, description, quickstart in PAGES:
    head = re.sub(r'<title>.*?</title>', f'<title>{html.escape(title)} — GamePKG</title>', TEMPLATE)
    head = re.sub(r'<meta name="description" content="[^"]*">',
                  f'<meta name="description" content="{html.escape(description, quote=True)}">', head)
    body = markdown.markdown((ROOT / source).read_text(), extensions=['fenced_code', 'tables'])
    current = '../' + destination.removeprefix('html/')
    header = HEADER.replace(' aria-current="page"', '').replace(
        f'href="{current}"', f'href="{current}" aria-current="page"')
    output = head + '<body>' + header + '<main>\n'
    output += body + '\n<footer>'
    output += '<a href="../support/index.html">Support GamePKG</a> · <a href="../guide/allowlist.html">Game source policy</a> · '
    output += f'<a href="https://github.com/centrexity/GamePKG/blob/main/{source}">Documentation source</a> · GamePKG · Apache 2.0'
    output += '</footer>\n</main></body></html>\n'
    (ROOT / destination).write_text(output)
    print(destination)
