#!/usr/bin/env python3
"""Lists the tools that Lenz installs, each with its pinned version and the newest one published: `name pinned newest`.

Reads the table in `recipes.rs` and asks npm, RubyGems, Go's module proxy, GitHub, Maven Central and Eclipse, without a key.
It changes nothing: a new version goes into the table by hand, with its size and SHA-256, after it was tried.
"""
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import re
import sys
import urllib.request

TABLE = Path(__file__).resolve().parent.parent / 'crates/code-core/src/semantics/installer/recipes.rs'


def fetch(url):
    with urllib.request.urlopen(url, timeout=20) as answer:
        return answer.read(4 << 20).decode()


def field(name):
    return lambda text: json.JSONDecoder().raw_decode(text)[0][name]


def newest_folder(text):
    return max(re.findall(r'milestones/(\d+\.\d+\.\d+)', text), key=lambda version: [int(part) for part in version.split('.')])


def source(url):
    """Where the newest version of what `url` downloads is said, and how it is read there."""
    if repo := re.match(r'https://github\.com/([^/]+/[^/]+)/releases/', url):
        return f'https://api.github.com/repos/{repo[1]}/releases/latest', field('tag_name')
    if maven := re.match(r'(https://repo1\.maven\.org/.+)/[^/]+/[^/]+$', url):
        return f'{maven[1]}/maven-metadata.xml', lambda text: re.search(r'<release>([^<]+)', text)[1]
    if eclipse := re.match(r'(https://download\.eclipse\.org/.+/milestones/)', url):
        return eclipse[1], newest_folder
    raise ValueError(f'no list of versions is known for {url}')


def recipes(text):
    """`(name, pinned version, where the newest is said, how it is read)`, for each package of an npm recipe too."""
    text = text[text.index('pub static RECIPES'):]
    for name, kind, body in re.findall(r'^    \("([\w-]+)", Recipe::(\w+)(.*?)(?=^    \("|^\];)', text, re.M | re.S):
        if kind == 'Npm':
            for at, package in enumerate(re.findall(r'"([^"]+)"', body)):
                package, pinned = package.rsplit('@', 1)
                yield name if at == 0 else f'{name} {package}', pinned, f'https://registry.npmjs.org/{package}/latest', field('version')
            continue
        pinned = re.search(r'version: "([^"]+)"', body)[1]
        if kind == 'Gem':
            yield name, pinned, f'https://rubygems.org/api/v1/versions/{name}/latest.json', field('version')
        elif kind == 'Go':
            yield name, pinned, f'https://proxy.golang.org/golang.org/x/tools/{name}/@latest', field('Version')
        else:
            yield name, pinned, *source(re.search(r'url: "([^"]+)"', body)[1])


def main():
    def ask(recipe):
        name, pinned, url, read = recipe
        try:
            return name, pinned, read(fetch(url)).removeprefix('v'), True
        except Exception as why:
            return name, pinned, f'unknown: {why}', False

    with ThreadPoolExecutor() as pool:
        rows = list(pool.map(ask, recipes(TABLE.read_text())))
    for name, pinned, newest, _ in rows:
        print(f'{name:45} {pinned:12} {newest}')
    return 0 if all(row[3] for row in rows) else 1


if __name__ == '__main__':
    sys.exit(main())
