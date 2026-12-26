#!/usr/bin/env python3
"""Extract and normalise every public function signature from a Soroban lib.rs.

Usage:
    python3 scripts/extract_spec.py contracts/hamplard/src/lib.rs

Prints one normalised signature per line, suitable for sorting and diffing.
The output is intentionally stable: whitespace is collapsed, `{` and body are
stripped, and trailing punctuation is removed.
"""

import re
import sys


def extract_signatures(path: str) -> list[str]:
    with open(path) as f:
        lines = f.readlines()

    signatures = []
    i = 0
    while i < len(lines):
        line = lines[i]
        # Match `pub fn` but not `pub(crate) fn`
        if re.match(r"\s+pub fn ", line) and "pub(crate)" not in line:
            # Accumulate lines until we hit the opening brace `{`
            sig_parts = []
            j = i
            while j < len(lines):
                sig_parts.append(lines[j].rstrip())
                if "{" in lines[j]:
                    break
                j += 1

            raw = " ".join(sig_parts)
            # Strip the function body — everything from `{` onward
            brace_pos = raw.rfind("{")
            if brace_pos != -1:
                raw = raw[:brace_pos]
            # Collapse whitespace
            sig = " ".join(raw.split())
            # Remove a trailing comma before the closing paren for consistency
            sig = re.sub(r",\s*\)", ")", sig)
            # Normalise space after opening paren: `( env` → `(env`
            sig = re.sub(r"\(\s+", "(", sig)
            # Strip any trailing whitespace or commas
            sig = sig.rstrip(", ")
            if sig:
                signatures.append(sig)
            i = j + 1
        else:
            i += 1

    return signatures


def main() -> None:
    if len(sys.argv) < 2:
        print(f"Usage: {sys.argv[0]} <path/to/lib.rs>", file=sys.stderr)
        sys.exit(1)

    sigs = extract_signatures(sys.argv[1])
    # Sort so the output is deterministic regardless of declaration order.
    for sig in sorted(sigs):
        print(sig)


if __name__ == "__main__":
    main()
