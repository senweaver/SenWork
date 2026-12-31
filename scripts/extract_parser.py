"""Extract tool_call_parser code from loop_.rs into a sibling module.

Reads src/agent/loop_.rs as UTF-8 bytes, finds top-level items by name,
emits them into src/agent/tool_call_parser.rs with proper imports, and
rewrites loop_.rs with the items removed.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOOP_RS = ROOT / "src" / "agent" / "loop_.rs"
OUT_RS = ROOT / "src" / "agent" / "tool_call_parser.rs"

TARGETS = [
    "parse_arguments_value",
    "parse_tool_call_id",
    "parse_tool_call_value",
    "parse_tool_calls_from_json_value",
    "is_xml_meta_tag",
    "XML_OPEN_TAG_RE",
    "MINIMAX_INVOKE_RE",
    "MINIMAX_PARAMETER_RE",
    "extract_xml_pairs",
    "parse_xml_tool_calls",
    "parse_minimax_invoke_calls",
    "TOOL_CALL_OPEN_TAGS",
    "TOOL_CALL_CLOSE_TAGS",
    "find_first_tag",
    "matching_tool_call_close_tag",
    "extract_first_json_value_with_end",
    "strip_leading_close_tags",
    "extract_json_values",
    "find_json_end",
    "parse_xml_attribute_tool_calls",
    "parse_perl_style_tool_calls",
    "parse_function_call_tool_calls",
    "map_tool_name_alias",
    "is_url_like",
    "parse_glm_style_tool_calls",
    "default_param_for_tool",
    "parse_glm_shortened_body",
    "parse_tool_calls",
    "scan_bare_json_tool_calls",
    "strip_think_tags",
    "strip_tool_result_blocks",
    "detect_tool_call_parse_issue",
    "parse_structured_tool_calls",
    "ParsedToolCall",
]

PUB_CRATE_TARGETS = {
    "parse_tool_calls",
    "parse_structured_tool_calls",
    "detect_tool_call_parse_issue",
    "ParsedToolCall",
}


def is_top_level_item_start(line: str) -> str | None:
    """Return the top-level item kind for this raw line if it starts one."""
    if line.startswith("#[derive"):
        return "derive"
    if line.startswith("#["):
        return "attr"
    prefixes = [
        ("fn ", "fn"),
        ("async fn ", "fn"),
        ("pub fn ", "fn"),
        ("pub(crate) fn ", "fn"),
        ("pub async fn ", "fn"),
        ("pub(crate) async fn ", "fn"),
        ("const ", "const"),
        ("pub const ", "const"),
        ("pub(crate) const ", "const"),
        ("static ", "static"),
        ("pub static ", "static"),
        ("pub(crate) static ", "static"),
        ("struct ", "struct"),
        ("pub struct ", "struct"),
        ("pub(crate) struct ", "struct"),
        ("enum ", "enum"),
        ("pub enum ", "enum"),
        ("pub(crate) enum ", "enum"),
        ("impl ", "impl"),
    ]
    for pref, kind in prefixes:
        if line.startswith(pref):
            return kind
    return None


def find_brace_end(lines: list[str], start_i: int) -> int:
    """Find the line containing the closing `}` of the item starting at start_i.

    Handles Rust string/char literals, raw strings, and line/block comments.
    """
    depth = 0
    started = False
    i = start_i
    in_line_comment = False
    in_block_comment = 0
    in_string = False
    in_char = False
    raw_hashes = 0
    in_raw_string = False
    while i < len(lines):
        line = lines[i]
        j = 0
        in_line_comment = False
        while j < len(line):
            ch = line[j]
            nxt = line[j + 1] if j + 1 < len(line) else ""
            if in_line_comment:
                break
            if in_block_comment:
                if ch == "*" and nxt == "/":
                    in_block_comment -= 1
                    j += 2
                    continue
                if ch == "/" and nxt == "*":
                    in_block_comment += 1
                    j += 2
                    continue
                j += 1
                continue
            if in_raw_string:
                if ch == '"':
                    if all(line[j + 1 + k : j + 2 + k] == "#" for k in range(raw_hashes)):
                        in_raw_string = False
                        j += 1 + raw_hashes
                        raw_hashes = 0
                        continue
                j += 1
                continue
            if in_string:
                if ch == "\\":
                    j += 2
                    continue
                if ch == '"':
                    in_string = False
                j += 1
                continue
            if in_char:
                if ch == "\\":
                    j += 2
                    continue
                if ch == "'":
                    in_char = False
                j += 1
                continue
            if ch == "/" and nxt == "/":
                in_line_comment = True
                break
            if ch == "/" and nxt == "*":
                in_block_comment += 1
                j += 2
                continue
            if ch == "r" and (nxt == '"' or nxt == "#"):
                k = j + 1
                hashes = 0
                while k < len(line) and line[k] == "#":
                    hashes += 1
                    k += 1
                if k < len(line) and line[k] == '"':
                    in_raw_string = True
                    raw_hashes = hashes
                    j = k + 1
                    continue
                j += 1
                continue
            if ch == 'b' and nxt == '"':
                in_string = True
                j += 2
                continue
            if ch == '"':
                in_string = True
                j += 1
                continue
            if ch == "'":
                end = j + 1
                escaped = False
                max_scan = min(len(line), j + 20)
                close = -1
                while end < max_scan:
                    c = line[end]
                    if escaped:
                        escaped = False
                        end += 1
                        continue
                    if c == "\\":
                        escaped = True
                        end += 1
                        continue
                    if c == "'":
                        close = end
                        break
                    end += 1
                if close != -1:
                    j = close + 1
                    continue
                j += 1
                continue
            if ch == "{":
                depth += 1
                started = True
            elif ch == "}":
                depth -= 1
                if started and depth == 0:
                    return i
            j += 1
        i += 1
    return len(lines) - 1


def find_simple_end(lines: list[str], start_i: int) -> int:
    """Find end of a single-statement item (const/static), terminated by ;
    possibly after a brace-block initializer.
    """
    s = lines[start_i]
    if "{" in s:
        return find_brace_end(lines, start_i)
    if s.rstrip().endswith(";"):
        return start_i
    for i in range(start_i + 1, len(lines)):
        if "{" in lines[i]:
            return find_brace_end(lines, i)
        if lines[i].rstrip().endswith(";"):
            return i
    return len(lines) - 1


def find_item_blocks(lines: list[str]) -> list[tuple[int, int, str, str]]:
    """Return [(start, end, kind, name), ...] of every top-level item.

    `start` is the line of the first attribute (or item if no attr).
    """
    out: list[tuple[int, int, str, str]] = []
    i = 0
    while i < len(lines):
        line = lines[i]
        kind = is_top_level_item_start(line)
        if kind is None:
            i += 1
            continue
        attr_start = i
        j = i
        while j < len(lines) and is_top_level_item_start(lines[j]) in {"derive", "attr"}:
            j += 1
        if j >= len(lines):
            break
        actual_kind = is_top_level_item_start(lines[j])
        header = lines[j]
        if actual_kind in ("fn", "struct", "enum"):
            end_i = find_brace_end(lines, j)
            m = re.search(
                r"\b(?:fn|struct|enum)\s+([A-Za-z_][A-Za-z0-9_]*)",
                header,
            )
            name = m.group(1) if m else "?"
            out.append((attr_start, end_i, actual_kind, name))
            i = end_i + 1
            continue
        if actual_kind in ("const", "static"):
            end_i = find_simple_end(lines, j)
            m = re.search(
                r"\b(?:const|static)\s+([A-Za-z_][A-Za-z0-9_]*)",
                header,
            )
            name = m.group(1) if m else "?"
            out.append((attr_start, end_i, actual_kind, name))
            i = end_i + 1
            continue
        if actual_kind == "impl":
            end_i = find_brace_end(lines, j)
            out.append((attr_start, end_i, "impl", "(impl)"))
            i = end_i + 1
            continue
        i = j + 1
    return out


def rewrite_visibility(block: str, kind: str, name: str) -> str:
    """Ensure the item is pub(crate) when needed."""
    lines = block.split("\n")
    for k, ll in enumerate(lines):
        if kind == "fn" and re.match(r"^(?:async\s+)?fn\s", ll):
            lines[k] = "pub(crate) " + ll
            break
        if kind == "struct" and ll.startswith("struct "):
            lines[k] = "pub(crate) " + ll
            break
        if kind == "enum" and ll.startswith("enum "):
            lines[k] = "pub(crate) " + ll
            break
        if kind == "const" and ll.startswith("const "):
            lines[k] = "pub(crate) " + ll
            break
        if kind == "static" and ll.startswith("static "):
            lines[k] = "pub(crate) " + ll
            break
        if ll.startswith("pub ") or ll.startswith("pub(crate)"):
            break
    return "\n".join(lines)


def make_struct_fields_pub_crate(block: str, kind: str) -> str:
    if kind != "struct":
        return block
    lines = block.split("\n")
    inside = False
    out_lines = []
    for ll in lines:
        if ll.startswith("pub(crate) struct ") or ll.startswith("struct "):
            inside = True
            out_lines.append(ll)
            continue
        if inside and ll.startswith("}"):
            inside = False
            out_lines.append(ll)
            continue
        if inside:
            m = re.match(r"^(\s+)(\w+\s*:)", ll)
            if m and not ll.lstrip().startswith("pub"):
                out_lines.append(m.group(1) + "pub(crate) " + ll.lstrip())
                continue
        out_lines.append(ll)
    return "\n".join(out_lines)


def main(argv: list[str]) -> None:
    dry_run = "--dry-run" in argv
    src = LOOP_RS.read_bytes().decode("utf-8")
    lines = src.split("\n")
    items = find_item_blocks(lines)

    extracted: list[tuple[int, int, str, str, str]] = []
    for start, end, kind, name in items:
        if name in TARGETS:
            block = "\n".join(lines[start : end + 1])
            if name in PUB_CRATE_TARGETS:
                block = rewrite_visibility(block, kind, name)
                if kind == "struct":
                    block = make_struct_fields_pub_crate(block, kind)
            else:
                block = rewrite_visibility(block, kind, name)
            extracted.append((start, end, kind, name, block))

    extracted_names = {n for *_, n, _ in extracted}
    missing = [n for n in TARGETS if n not in extracted_names]
    if missing:
        print(f"WARN: targets not found: {missing}", file=sys.stderr)

    print(f"Extracting {len(extracted)} items:")
    for s, e, k, n, _ in extracted:
        print(f"  {k:7s} {n:40s} lines {s + 1}-{e + 1}")

    header = (
        "// SPDX-License-Identifier: MIT\n"
        "// Copyright (c) 2025-2026 SenWeaverCoding\n"
        "// Licensed under the MIT License.\n"
        "\n"
        "use std::sync::LazyLock;\n"
        "\n"
        "use regex::Regex;\n"
        "\n"
        "use crate::providers::ToolCall;\n"
        "\n"
    )
    body = "\n\n".join(block for *_, block in extracted)
    out_text = header + body + "\n"

    if dry_run:
        (ROOT / "_tool_call_parser.preview.rs").write_bytes(out_text.encode("utf-8"))
        print(f"DRY RUN: wrote preview to _tool_call_parser.preview.rs ({len(out_text)} bytes)")
        return

    OUT_RS.write_bytes(out_text.encode("utf-8"))

    keep_indices = set(range(len(lines)))
    for start, end, _, _, _ in extracted:
        for k in range(start, end + 1):
            keep_indices.discard(k)
    new_lines = [lines[k] for k in sorted(keep_indices)]
    LOOP_RS.write_bytes("\n".join(new_lines).encode("utf-8"))


if __name__ == "__main__":
    main(sys.argv[1:])
