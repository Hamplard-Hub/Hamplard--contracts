#!/usr/bin/env python3
"""Check that the event catalogue, the code and the topic list stay in sync.

Enforces issue #913's acceptance criteria mechanically:

1. every ``env.events().publish(...)`` call site in ``src/lib.rs`` uses a
   topic symbol that is listed in ``src/events.rs::EVENT_TOPIC_NAMES``;
2. ``EVENT_TOPIC_NAMES`` contains no topic that no call site emits;
3. the catalogue table in ``docs/event-conventions.md`` contains exactly the
   same topic names, with no duplicates.

Run from anywhere; paths are resolved relative to this file.

    python3 contracts/hamplard/scripts/check_event_catalogue.py
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[3]
LIB_RS = REPO_ROOT / "contracts" / "hamplard" / "src" / "lib.rs"
EVENTS_RS = REPO_ROOT / "contracts" / "hamplard" / "src" / "events.rs"
DOC = REPO_ROOT / "docs" / "event-conventions.md"

PUBLISH_RE = re.compile(r"\.publish\(")
SYMBOL_RE = re.compile(
    r'Symbol::new\(\s*&?env\s*,\s*"([A-Za-z0-9_]+)"\s*\)'
)
NAME_OK_RE = re.compile(r"^[a-z0-9_]+$")


def publish_argument_sources(src: str):
    """Yield the raw argument text of every ``.publish(...)`` call."""
    for match in PUBLISH_RE.finditer(src):
        start = match.end()
        depth = 1
        i = start
        while depth > 0:
            if i >= len(src):
                break
            char = src[i]
            if char == "(":
                depth += 1
            elif char == ")":
                depth -= 1
            i += 1
        yield src[start : i - 1]


def topics_from_code(src: str) -> set[str]:
    names = set()
    for args in publish_argument_sources(src):
        # The topics tuple is the first top-level argument; scanning the whole
        # argument text is safe here because the topic symbol is always built
        # inline inside the topics tuple, before the data tuple.
        found = SYMBOL_RE.search(args)
        if found is None:
            raise SystemExit(
                "publish call without an inline topic Symbol — "
                "topic symbols must be built with Symbol::new(env, \"name\")"
            )
        names.add(found.group(1))
    return names


def names_from_events_rs(src: str) -> set[str]:
    return set(re.findall(r'"([a-z0-9_]+)",', src))


def names_from_doc(text: str) -> list[str]:
    names = []
    for line in text.splitlines():
        stripped = line.strip()
        if not stripped.startswith("| `"):
            continue
        rest = stripped[len("| `") :]
        name, _, tail = rest.partition("`")
        tail = tail.strip()
        if tail and not tail.startswith("|"):
            continue
        if NAME_OK_RE.match(name):
            names.append(name)
    return names


def main() -> int:
    lib = LIB_RS.read_text()
    events_rs = EVENTS_RS.read_text()
    doc = DOC.read_text()

    code_names = topics_from_code(lib)
    const_names = names_from_events_rs(events_rs)
    doc_names = names_from_doc(doc)

    failures = []

    unpublished = sorted(const_names - code_names)
    if unpublished:
        failures.append(
            "EVENT_TOPIC_NAMES lists topics no publish call emits: "
            + ", ".join(unpublished)
        )
    unlisted = sorted(code_names - const_names)
    if unlisted:
        failures.append(
            "publish call sites use topics missing from EVENT_TOPIC_NAMES: "
            + ", ".join(unlisted)
        )

    bad_style = sorted(n for n in code_names if not NAME_OK_RE.match(n))
    if bad_style:
        failures.append(
            "topics violate the snake_case naming convention: "
            + ", ".join(bad_style)
        )

    doc_set = set(doc_names)
    if len(doc_names) != len(doc_set):
        failures.append("catalogue table lists a duplicated topic")
    doc_missing = sorted(const_names - doc_set)
    if doc_missing:
        failures.append(
            "catalogue in docs/event-conventions.md is missing rows: "
            + ", ".join(doc_missing)
        )
    doc_extra = sorted(doc_set - const_names)
    if doc_extra:
        failures.append(
            "catalogue in docs/event-conventions.md lists stale topics: "
            + ", ".join(doc_extra)
        )

    if failures:
        for failure in failures:
            print(f"event catalogue check FAILED: {failure}", file=sys.stderr)
        return 1

    print(
        f"event catalogue ok: {len(code_names)} topics across "
        f"{lib.count('.publish(')} publish call sites, "
        f"{len(const_names)} names in EVENT_TOPIC_NAMES, "
        f"{len(doc_names)} catalogue rows"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
