#!/usr/bin/env python3
"""Generate the Hamplard contract API reference from Rustdoc and declarations."""

import argparse
import re
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCE = Path("contracts/hamplard/src/lib.rs")
OUTPUT = Path("docs/api.md")

IMPL = re.compile(r"(?m)^#\[contractimpl\]\s*\nimpl HamplardContract\s*\{(?P<body>.*?)^\}", re.S | re.M)
ENTRY = re.compile(r"(?m)^    pub fn (?P<name>\w+)\s*\((?P<args>.*?)\)\s*(?:->\s*(?P<result>[^\n{][^{]*?))?\s*\{(?P<body>.*?)^    \}", re.S | re.M)
DIRECT_AUTH = re.compile(r"\b(\w+)\.require_auth(?:_for_args)?\s*\(")
ROLE_AUTH = re.compile(r"Self::require_(admin|multi_admin)\s*\(\s*&?env\s*,\s*&?(\w+)(?:\s*,\s*&?(\w+))?")
ERROR = re.compile(r"\bError::([A-Z]\w*)\b")

GROUPS = (
    "Deployment and configuration", "Courses and instructors", "Enrollment and waitlists",
    "Certificates and completion", "Payments and earnings", "Refunds and arbitration",
    "Administration and upgrades",
)
FALLBACK_SUMMARIES = {
    "init": "Legacy initialization entry point with the same caller requirements and errors as [the constructor](#__constructor). Use the constructor for new deployments.",
    "register_course": "Register a new course for review.",
}


def area(name):
    if name in {"version", "__constructor", "init"}:
        return GROUPS[0]
    if re.search(r"refund|arbitration", name):
        return GROUPS[5]
    if re.search(r"certificat|complet", name) and "payment" not in name and "ledgers" not in name:
        return GROUPS[3]
    if re.search(r"waitlist|enrol", name) and name not in {
        "set_enrollment_start_ledger", "set_enrollment_expiry",
        "set_platform_enrollment_cap", "get_platform_enrollment_cap",
    }:
        return GROUPS[2]
    if re.search(r"fee|earning|balance|liabilit|payment|risk|token|treasury", name):
        return GROUPS[4]
    if re.search(r"course|instructor", name) and not re.search(r"freeze|max_.*limit|threshold", name):
        return GROUPS[1]
    return GROUPS[6]


def rustdoc(source, start):
    """Only consume adjacent outer Rustdoc; never attribute a helper's docs."""
    lines = []
    for line in reversed(source[:start].splitlines()):
        if re.match(r"^    #\[.*\]$", line):
            continue
        if not line.startswith("    ///"):
            break
        lines.append(line.removeprefix("    ///").removeprefix(" "))
    return re.sub(r"(?m)^#{1,6} ", "#### ", "\n".join(reversed(lines)).strip())


def signature(args, name, result):
    clean = re.sub(r"\s+", " ", args).strip().rstrip(",").strip()
    if result:
        return f"pub fn {name}({clean}) -> {' '.join(result.split())}"
    return f"pub fn {name}({clean})"


def inline(items):
    return ", ".join(f"`{item}`" for item in items)


def authorization(body):
    clauses = []
    for role, first, second in ROLE_AUTH.findall(body):
        if role == "admin":
            clauses.append(f"admin role: `{first}`")
        elif second:
            clauses.append(f"both admins: {inline((first, second))}")
    roles_only = {arg for _, a, b in ROLE_AUTH.findall(body) for arg in (a, b) if arg}
    signers = sorted(set(DIRECT_AUTH.findall(body)) - roles_only)
    if signers:
        clauses.append(f"explicit signer(s): {inline(signers)}")
    if not clauses:
        return "See the entry's Rustdoc and source for any caller requirements; no direct signer is listed here."
    return "; ".join(dict.fromkeys(clauses)) + ". See Rustdoc for role or path conditions."


def generate(source):
    methods = defaultdict(list)
    seen = set()
    for contract in IMPL.finditer(source):
        impl = contract["body"]
        exports = set(re.findall(r"(?m)^    pub fn (\w+)", impl))
        parsed = set()
        for entry in ENTRY.finditer(impl):
            name = entry["name"]
            if name in seen:
                raise ValueError(f"Duplicate exported name: {name}")
            seen.add(name)
            parsed.add(name)
            line = source.count("\n", 0, contract.start("body") + entry.start()) + 1
            docs = rustdoc(impl, entry.start()) or FALLBACK_SUMMARIES.get(name)
            body = entry["body"]
            errors = sorted(set(ERROR.findall(body)))
            error_text = inline(errors) if errors else "No explicit contract error named in this entry."
            methods[area(name)].append("\n".join([
                f"### `{name}`", "",
                f"[Source](../{SOURCE}#L{line})", "",
                "```rust", signature(entry["args"], name, entry["result"]), "```", "",
                docs or "", "",
                f"**Authorization:** {authorization(body)}  ",
                f"**Contract errors named in this entry:** {error_text}",
            ]))
        if exports != parsed:
            raise ValueError(f"Unable to parse exported declarations: {sorted(exports - parsed)}")
    if not seen:
        raise ValueError("No Hamplard contract entry points found")

    output = [
        "# Hamplard contract API", "",
        "<!-- Generated by scripts/generate-api-docs.py; do not edit by hand. -->", "",
        f"{len(seen)} public declarations, including the deployment constructor.", "",
        "`env: Env` is supplied by Soroban; it is not a caller-provided argument.",
        "Signatures include argument and return types as defined in Rust.",
        "Authorization and named errors summarize explicit calls in the entry and its Rustdoc.",
        "These lists are not exhaustive: helper calls, other contracts and the Soroban host can enforce additional requirements or return additional errors.",
        "See the [error code table](../README.md#error-codes) for numeric contract errors.", "",
        "## Contents", "",
        *(f"- [{group}](#{group.lower().replace(' ', '-')})" for group in GROUPS if methods[group]),
    ]
    for group in GROUPS:
        if methods[group]:
            output.extend(("", f"## {group}", "", "\n\n".join(sorted(methods[group]))))
    return "\n".join(output).rstrip() + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="Fail if docs/api.md is out of date")
    mode.add_argument("--stdout", action="store_true", help="Print the reference without writing")
    args = parser.parse_args()
    generated = generate((ROOT / SOURCE).read_text(encoding="utf-8"))
    output = ROOT / OUTPUT
    if args.stdout:
        print(generated, end="")
    elif args.check:
        if not output.is_file() or output.read_text(encoding="utf-8") != generated:
            parser.exit(1, f"{OUTPUT} is out of date; run python3 scripts/generate-api-docs.py\n")
        print(f"{OUTPUT} is up to date")
    else:
        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_text(generated, encoding="utf-8")


if __name__ == "__main__":
    main()
