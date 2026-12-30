#!/usr/bin/env python3
"""Offline developer-only retrieval over Monsti's explicit documentation scope."""

import argparse
from collections import Counter
from dataclasses import dataclass
import json
import math
import os
from pathlib import Path, PurePosixPath
import re
import stat
import sys

ROOT = Path(__file__).resolve().parents[1]
# Security boundary and completeness contract. Extending the corpus requires an
# intentional code/index change; an index edit alone cannot include other files.
ALLOWED_DOCS = frozenset({
    "AGENTS.md", "CONTEXT.md", "README.md", "specs/product.md", "specs/core.md",
    "crates/core/CONTEXT.md", "crates/linux/CONTEXT.md", "docs/assets.md",
    "docs/RELEASE-0.1.0-alpha.1.md",
})
INDEX_PATH = "knowledge/index.json"
MAX_DOC_BYTES = 64 * 1024
MAX_CHUNK_CHARS = 800
MAX_QUERY_CHARS = 512
MAX_LIMIT = 12
TOKEN = re.compile(r"[a-z0-9]+", re.IGNORECASE | re.ASCII)
HEADING = re.compile(r"^(#{1,6})[ \t]+(.+?)\s*#*\s*$")
FENCE = re.compile(r"^\s{0,3}(`{3,}|~{3,})")


class CorpusError(ValueError):
    """Invalid or unsafe documentation corpus; no partial query is returned."""


@dataclass(frozen=True)
class Chunk:
    path: str
    heading: str
    excerpt: str
    ordinal: int
    tags: tuple[str, ...]


def _check_relative(relative: str) -> tuple[str, ...]:
    if relative not in ALLOWED_DOCS and relative != INDEX_PATH:
        raise CorpusError("Path is outside the explicit documentation allowlist.")
    p = PurePosixPath(relative)
    if p.is_absolute() or any(x in ("", ".", "..") for x in p.parts) or "\\" in relative:
        raise CorpusError("Unsafe documentation path.")
    return p.parts


def safe_read(root: Path, relative: str) -> str:
    """Read a bounded UTF-8 regular file, without following a symlink.

    Walk directories by descriptor on POSIX to avoid following an exchanged
    parent directory. Portable fallback verifies containment and inode identity
    before reading; it does not permit symlinks in the indexed path.
    """
    parts = _check_relative(relative)
    root = root.resolve(strict=True)
    flags = os.O_RDONLY | getattr(os, "O_CLOEXEC", 0) | getattr(os, "O_NONBLOCK", 0)
    nofollow = getattr(os, "O_NOFOLLOW", 0)
    directory_flag = getattr(os, "O_DIRECTORY", 0)
    file_fd = None
    try:
        if os.open in os.supports_dir_fd and nofollow and directory_flag:
            dir_fd = os.open(root, flags | directory_flag)
            try:
                for part in parts[:-1]:
                    next_fd = os.open(part, flags | directory_flag | nofollow, dir_fd=dir_fd)
                    os.close(dir_fd)
                    dir_fd = next_fd
                file_fd = os.open(parts[-1], flags | nofollow, dir_fd=dir_fd)
            finally:
                os.close(dir_fd)
        else:
            path = root
            for part in parts:
                path /= part
                if path.is_symlink():
                    raise CorpusError("Symlink in indexed path.")
            canonical = path.resolve(strict=True)
            if not canonical.is_relative_to(root):
                raise CorpusError("Documentation path escapes the repository.")
            before = path.lstat()
            if not stat.S_ISREG(before.st_mode):
                raise CorpusError("Indexed path is not a regular file.")
            file_fd = os.open(path, flags | nofollow)
            current = os.fstat(file_fd)
            if (before.st_dev, before.st_ino) != (current.st_dev, current.st_ino):
                raise CorpusError("Indexed path changed while opening.")
        info = os.fstat(file_fd)
        if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_DOC_BYTES:
            raise CorpusError("Indexed path is not a bounded regular file.")
        with os.fdopen(file_fd, "rb") as handle:
            file_fd = None
            data = handle.read(MAX_DOC_BYTES + 1)
        if len(data) > MAX_DOC_BYTES:
            raise CorpusError("Indexed file exceeds size limit.")
        return data.decode("utf-8")
    except (OSError, UnicodeError) as exc:
        # Do not echo external paths or data from an invalid corpus.
        raise CorpusError(f"Unable to read allowed document {relative} safely.") from exc
    finally:
        if file_fd is not None:
            os.close(file_fd)


def validate_index(value: object) -> tuple[tuple[str, tuple[str, ...]], ...]:
    if not isinstance(value, dict) or set(value) != {"schema", "scope", "retrieval", "documents"}:
        raise CorpusError("Invalid documentation index shape.")
    if value["schema"] != "monsti.documentation-index.v1" or value["scope"] != "monsti-only":
        raise CorpusError("Documentation index schema/scope mismatch.")
    if not isinstance(value["retrieval"], str) or len(value["retrieval"]) > 256:
        raise CorpusError("Invalid retrieval description.")
    rows = value["documents"]
    if not isinstance(rows, list) or len(rows) != len(ALLOWED_DOCS):
        raise CorpusError("Documentation index is incomplete or contains extra paths.")
    seen = set()
    result = []
    for row in rows:
        if not isinstance(row, dict) or set(row) != {"path", "tags"}:
            raise CorpusError("Invalid documentation row.")
        path, tags = row["path"], row["tags"]
        if not isinstance(path, str) or path not in ALLOWED_DOCS or path in seen:
            raise CorpusError("Unknown, unsafe or duplicate indexed path.")
        if not isinstance(tags, list) or not 1 <= len(tags) <= 16 or any(
            not isinstance(tag, str) or not re.fullmatch(r"[a-z0-9-]{1,32}", tag) for tag in tags
        ) or len(set(tags)) != len(tags):
            raise CorpusError("Invalid or duplicate document tags.")
        seen.add(path)
        result.append((path, tuple(tags)))
    if seen != ALLOWED_DOCS:
        raise CorpusError("Indexed paths do not cover the explicit documentation contract.")
    return tuple(result)


def tokenize(text: str) -> list[str]:
    return TOKEN.findall(text.lower())


def bounded_text(text: str) -> list[str]:
    """Keep exact source substrings, cutting at whitespace when possible."""
    pieces = []
    text = text.strip()
    while text:
        if len(text) <= MAX_CHUNK_CHARS:
            pieces.append(text)
            break
        # Prefer paragraph boundaries to avoid starting the next excerpt
        # halfway through a statement when a coherent paragraph fits.
        boundary = text.rfind("\n\n", 0, MAX_CHUNK_CHARS + 1)
        if boundary < MAX_CHUNK_CHARS // 3:
            boundary = max(text.rfind("\n", 0, MAX_CHUNK_CHARS + 1), text.rfind(" ", 0, MAX_CHUNK_CHARS + 1))
        if boundary < MAX_CHUNK_CHARS // 3:
            boundary = MAX_CHUNK_CHARS
        pieces.append(text[:boundary].rstrip())
        text = text[boundary:].lstrip()
    return pieces


def markdown_chunks(path: str, text: str, tags: tuple[str, ...]) -> list[Chunk]:
    """Index heading-aware short excerpts; ignore headings inside code fences."""
    chunks = []
    buffer = []
    hierarchy = []
    fence = None
    ordinal = 0

    def flush():
        nonlocal ordinal
        heading = " / ".join(title for _, title in hierarchy) or "Introduction"
        heading = heading[:240]
        for excerpt in bounded_text("\n".join(buffer)):
            if excerpt:
                chunks.append(Chunk(path, heading, excerpt, ordinal, tags))
                ordinal += 1
        buffer.clear()

    for line in text.splitlines():
        marker = FENCE.match(line)
        if marker:
            char = marker.group(1)[0]
            length = len(marker.group(1))
            if fence is None:
                fence = (char, length)
            elif char == fence[0] and length >= fence[1] and not line[marker.end():].strip():
                fence = None
            buffer.append(line)
            continue
        header = HEADING.match(line) if fence is None else None
        if header:
            flush()
            depth = len(header.group(1))
            while hierarchy and hierarchy[-1][0] >= depth:
                hierarchy.pop()
            hierarchy.append((depth, header.group(2).strip()))
        else:
            buffer.append(line)
    flush()
    if not chunks:
        raise CorpusError(f"Indexed document has no retrievable text: {path}.")
    return chunks


def load_corpus(root: Path = ROOT) -> list[Chunk]:
    try:
        index = json.loads(safe_read(root, INDEX_PATH))
    except json.JSONDecodeError as exc:
        raise CorpusError("Malformed documentation index JSON.") from exc
    documents = validate_index(index)
    chunks = []
    for path, tags in documents:
        chunks.extend(markdown_chunks(path, safe_read(root, path), tags))
    if {chunk.path for chunk in chunks} != ALLOWED_DOCS:
        raise CorpusError("Documentation corpus is incomplete.")
    return chunks


def search(chunks: list[Chunk], query: str, limit: int = 5) -> list[dict]:
    """Return deterministic, source-addressed lexical BM25 excerpts."""
    if not isinstance(query, str) or len(query) > MAX_QUERY_CHARS or not 1 <= limit <= MAX_LIMIT:
        raise ValueError("Query or result limit is out of bounds.")
    terms = sorted(set(tokenize(query)))
    if not terms or not chunks:
        return []
    vectors = []
    for c in chunks:
        # Heading gets twice the lexical weight, tags/path once. The ranking
        # does not infer a fact from a heading or fabricate excerpt text.
        words = tokenize(c.excerpt) + 2 * tokenize(c.heading) + tokenize(c.path) + tokenize(" ".join(c.tags))
        vectors.append(Counter(words))
    lengths = [sum(v.values()) for v in vectors]
    mean_len = max(1.0, sum(lengths) / len(vectors))
    dfs = {term: sum(term in v for v in vectors) for term in terms}
    k1, b = 1.2, 0.75
    ranked = []
    for chunk, vector, length in zip(chunks, vectors, lengths):
        score = 0.0
        body_terms = set(tokenize(chunk.excerpt))
        for term in terms:
            frequency = vector.get(term, 0)
            if not frequency:
                continue
            df = dfs[term]
            idf = math.log1p((len(vectors) - df + 0.5) / (df + 0.5))
            score += idf * frequency * (k1 + 1) / (frequency + k1 * (1 - b + b * length / mean_len))
            # Prefer a matching source passage to an incidental tag/heading
            # match, while still allowing short continuation paragraphs.
            if term in body_terms:
                score += 0.6 * idf
        if score:
            # Authoritative behavioral specs win close lexical ties over
            # implementation/asset descriptions; never fabricate a match.
            if chunk.path.startswith("specs/"):
                score *= 1.05
            ranked.append((score, chunk))
    ranked.sort(key=lambda hit: (-hit[0], hit[1].path, hit[1].ordinal))
    # Tags and a long document can otherwise crowd out all other components.
    # Keep up to two excerpts per source in this compact handoff.
    per_source = Counter()
    results = []
    for score, chunk in ranked:
        if per_source[chunk.path] >= 2:
            continue
        per_source[chunk.path] += 1
        results.append({"path": chunk.path, "heading": chunk.heading, "excerpt": chunk.excerpt,
                        "score": round(score, 6)})
        if len(results) == limit:
            break
    return results


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("query", nargs="*", help="English keywords or question")
    parser.add_argument("--check", action="store_true", help="validate the complete allowlisted index")
    parser.add_argument("--limit", type=int, default=5, choices=range(1, MAX_LIMIT + 1))
    parser.add_argument("--json", action="store_true", help="emit source-addressed JSON results")
    args = parser.parse_args(argv)
    if args.check and args.query:
        parser.error("--check does not take a query")
    if not args.check and not args.query:
        parser.error("provide query words or --check")
    try:
        chunks = load_corpus()
        if args.check:
            info = {"documents": len({c.path for c in chunks}), "chunks": len(chunks), "scope": "monsti-only"}
            if args.json:
                print(json.dumps(info, ensure_ascii=False))
            else:
                print(f"MONSTI_INDEX_OK documents={info['documents']} chunks={info['chunks']}")
            return 0
        results = search(chunks, " ".join(args.query), args.limit)
        if args.json:
            print(json.dumps(results, ensure_ascii=False, indent=2))
        elif not results:
            print("No matching documentation excerpts.")
        else:
            for i, result in enumerate(results, 1):
                print(f"{i}. {result['path']} — {result['heading']} ({result['score']:.3f})")
                print(result["excerpt"])
                print()
        return 0
    except (CorpusError, ValueError) as exc:
        print(f"Monsti documentation retrieval: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
