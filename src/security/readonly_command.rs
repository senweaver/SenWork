// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::policy::{cmd_builtin_prefix, contains_cmd_variable_expansion};

const NULL_TARGETS: &[&str] = &["nul", "/dev/null", "$null", "&1", "&2"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialect {
    Posix,
    Cmd,
    PowerShell,
}

impl Dialect {
    fn of(powershell: bool) -> Self {
        if powershell {
            Self::PowerShell
        } else if cfg!(windows) {
            Self::Cmd
        } else {
            Self::Posix
        }
    }
}

struct Segment {
    text: String,
    expands_variables: bool,
}

#[derive(Default)]
struct Word {
    text: String,
    glob: bool,
    leading_glob: bool,
}

enum Verdict {
    Plain,
    Checked(bool),
    Unknown,
}

fn push_segment(segments: &mut Vec<Segment>, current: &mut String, expands: &mut bool) {
    segments.push(Segment {
        text: std::mem::take(current),
        expands_variables: std::mem::take(expands),
    });
}

fn split_segments(command: &str, dialect: Dialect) -> Option<Vec<Segment>> {
    let chars: Vec<char> = command.chars().collect();
    if dialect == Dialect::Cmd && contains_cmd_variable_expansion(command) {
        return None;
    }
    let mut segments: Vec<Segment> = Vec::new();
    let mut current = String::new();
    let mut expands = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if in_single {
            current.push(c);
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        match dialect {
            Dialect::PowerShell => {
                if c == '`' {
                    current.push(c);
                    if let Some(n) = next {
                        current.push(n);
                    }
                    i += 2;
                    continue;
                }
                if c == '$' {
                    if next == Some('(') {
                        return None;
                    }
                    if next.is_some_and(|n| !n.is_whitespace() && !matches!(n, '"' | '\'' | ')')) {
                        expands = true;
                    }
                }
            }
            Dialect::Posix => {
                if c == '`' {
                    return None;
                }
                if c == '\\' {
                    current.push(c);
                    if let Some(n) = next {
                        current.push(n);
                    }
                    i += 2;
                    continue;
                }
                if c == '$' {
                    match next {
                        Some('(') => return None,
                        Some('{')
                            if chars
                                .get(i + 2)
                                .is_some_and(|ch| ch.is_whitespace() || *ch == '|') =>
                        {
                            return None;
                        }
                        Some('\'' | '"') if !in_double => return None,
                        Some(n)
                            if n.is_ascii_alphanumeric()
                                || matches!(n, '_' | '{' | '@' | '*' | '#' | '?' | '!' | '$' | '-') =>
                        {
                            expands = true;
                        }
                        _ => {}
                    }
                }
            }
            Dialect::Cmd => {
                if c == '$' && next == Some('(') {
                    return None;
                }
                if c == '^' && !in_double {
                    return None;
                }
            }
        }
        if in_double {
            current.push(c);
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        match c {
            '\'' if dialect != Dialect::Cmd => {
                in_single = true;
                current.push(c);
            }
            '"' => {
                in_double = true;
                current.push(c);
            }
            '\n' | '\r' | ';' => push_segment(&mut segments, &mut current, &mut expands),
            '&' => {
                if next == Some('&') {
                    push_segment(&mut segments, &mut current, &mut expands);
                    i += 2;
                    continue;
                }
                if next == Some('>') {
                    let (target, consumed) = redirect_target(&chars, i + 2);
                    if !is_null_target(&target) {
                        return None;
                    }
                    i += 2 + consumed;
                    continue;
                }
                if dialect == Dialect::PowerShell && current.trim().is_empty() {
                    i += 1;
                    continue;
                }
                push_segment(&mut segments, &mut current, &mut expands);
            }
            '|' => {
                push_segment(&mut segments, &mut current, &mut expands);
                if next == Some('|') {
                    i += 2;
                    continue;
                }
            }
            '>' => {
                let mut start = i + 1;
                if next == Some('>') {
                    start += 1;
                }
                let (target, consumed) = redirect_target(&chars, start);
                if !is_null_target(&target) {
                    return None;
                }
                while current
                    .chars()
                    .last()
                    .is_some_and(|ch| ch.is_ascii_digit() || ch == '*')
                {
                    current.pop();
                }
                i = start + consumed;
                continue;
            }
            '<' => {
                if next == Some('(') {
                    return None;
                }
                current.push(c);
            }
            '(' if dialect == Dialect::PowerShell || current.trim().is_empty() => return None,
            '@' if dialect == Dialect::PowerShell
                && current.chars().last().is_none_or(char::is_whitespace)
                && next.is_some_and(|n| {
                    n.is_ascii_alphabetic() || matches!(n, '(' | '{' | '"' | '\'' | '_')
                }) =>
            {
                return None;
            }
            '{' => {
                let at_word_start = current
                    .chars()
                    .last()
                    .is_none_or(|ch| ch.is_whitespace() || ch == '|');
                if dialect == Dialect::PowerShell || at_word_start {
                    return None;
                }
                current.push(c);
            }
            _ => current.push(c),
        }
        i += 1;
    }
    if in_single || in_double {
        return None;
    }
    push_segment(&mut segments, &mut current, &mut expands);
    Some(
        segments
            .into_iter()
            .map(|segment| Segment {
                text: segment.text.trim().to_string(),
                expands_variables: segment.expands_variables,
            })
            .filter(|segment| !segment.text.is_empty())
            .collect(),
    )
}

fn redirect_target(chars: &[char], start: usize) -> (String, usize) {
    let mut idx = start;
    while idx < chars.len() && chars[idx].is_whitespace() {
        idx += 1;
    }
    let mut target = String::new();
    while idx < chars.len() {
        let ch = chars[idx];
        if ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '\n' | '\r') && !target.is_empty()
        {
            break;
        }
        target.push(ch);
        idx += 1;
    }
    (target, idx - start)
}

fn is_null_target(target: &str) -> bool {
    let t = target.trim().trim_matches('"').trim_matches('\'');
    NULL_TARGETS.iter().any(|n| t.eq_ignore_ascii_case(n))
}

fn tokenize(segment: &str, dialect: Dialect) -> Vec<Word> {
    let escape = match dialect {
        Dialect::Posix => Some('\\'),
        Dialect::PowerShell => Some('`'),
        Dialect::Cmd => None,
    };
    let mut words = Vec::new();
    let mut current = Word::default();
    let mut has_word = false;
    let mut quote: Option<char> = None;
    let mut chars = segment.chars();
    while let Some(c) = chars.next() {
        if Some(c) == escape && quote != Some('\'') {
            if let Some(escaped) = chars.next() {
                current.text.push(escaped);
                has_word = true;
            }
            continue;
        }
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else {
                    current.text.push(c);
                }
            }
            None => {
                if c == '"' || (c == '\'' && dialect != Dialect::Cmd) {
                    quote = Some(c);
                    has_word = true;
                } else if c.is_whitespace() {
                    if has_word {
                        words.push(std::mem::take(&mut current));
                        has_word = false;
                    }
                } else {
                    if dialect != Dialect::Cmd && matches!(c, '*' | '?' | '[') {
                        current.glob = true;
                        if !has_word {
                            current.leading_glob = true;
                        }
                    }
                    current.text.push(c);
                    has_word = true;
                }
            }
        }
    }
    if has_word {
        words.push(current);
    }
    words
}

fn program_basename(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .to_ascii_lowercase();
    for suffix in [".exe", ".cmd", ".bat", ".com"] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            return stripped.to_string();
        }
    }
    base
}

fn program_path_is_trusted(raw: &str) -> bool {
    if !raw.contains(['/', '\\']) {
        return true;
    }
    let bytes = raw.as_bytes();
    raw.starts_with('/')
        || raw.starts_with("\\\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'))
}

fn has_any(args: &[String], flags: &[&str]) -> bool {
    args.iter().any(|a| {
        let lower = a.to_ascii_lowercase();
        flags
            .iter()
            .any(|f| lower == *f || lower.starts_with(&format!("{f}=")))
    })
}

fn only_version_query(args: &[String]) -> bool {
    !args.is_empty()
        && args.iter().all(|a| {
            matches!(
                a.to_ascii_lowercase().as_str(),
                "--version" | "-v" | "version" | "-version" | "--help" | "-h" | "help"
            )
        })
}

fn only_flag_version_query(args: &[String]) -> bool {
    !args.is_empty()
        && args.iter().all(|a| {
            matches!(
                a.to_ascii_lowercase().as_str(),
                "--version" | "-v" | "-version" | "--help" | "-h"
            )
        })
}

fn positional_count(args: &[String], value_flags: &[&str]) -> usize {
    let mut count = 0usize;
    let mut skip_value = false;
    for arg in args {
        if skip_value {
            skip_value = false;
            continue;
        }
        if arg.len() > 1 && arg.starts_with('-') {
            skip_value = value_flags.contains(&arg.as_str());
            continue;
        }
        count += 1;
    }
    count
}

fn short_cluster_has(args: &[String], flag: char) -> bool {
    args.iter()
        .any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains(flag))
}

fn date_is_read_only(args: &[String]) -> bool {
    let mut expects_value = false;
    for arg in args {
        if expects_value {
            expects_value = false;
            continue;
        }
        if arg.starts_with('+') || arg.eq_ignore_ascii_case("/t") {
            continue;
        }
        match arg.as_str() {
            "-d" | "--date" | "-r" | "--reference" => expects_value = true,
            "-s" | "--set" => return false,
            other if other.starts_with("--set=") => return false,
            other if other.starts_with('-') => {}
            _ => return false,
        }
    }
    true
}

fn hostname_is_read_only(args: &[String]) -> bool {
    args.iter().all(|a| {
        matches!(
            a.as_str(),
            "-f" | "--fqdn"
                | "--long"
                | "-s"
                | "--short"
                | "-i"
                | "--ip-address"
                | "-I"
                | "--all-ip-addresses"
                | "-d"
                | "--domain"
                | "-A"
                | "--all-fqdns"
                | "-V"
                | "--version"
                | "-h"
                | "--help"
        )
    })
}

fn wsl_is_read_only(args: &[String]) -> bool {
    !args.is_empty()
        && args.iter().all(|a| {
            matches!(
                a.to_ascii_lowercase().as_str(),
                "-l" | "--list"
                    | "-v"
                    | "--verbose"
                    | "--all"
                    | "--running"
                    | "-q"
                    | "--quiet"
                    | "--status"
                    | "--version"
                    | "--help"
            )
        })
}

fn certutil_is_read_only(args: &[String]) -> bool {
    args.first()
        .is_some_and(|a| a.eq_ignore_ascii_case("-hashfile"))
        && args
            .iter()
            .skip(1)
            .all(|a| !a.starts_with('-') && !a.starts_with('/'))
}

fn less_is_read_only(args: &[String]) -> bool {
    !args.iter().any(|a| {
        a.starts_with("-o")
            || a.starts_with("-O")
            || a.starts_with('+')
            || a.to_ascii_lowercase().starts_with("--log-file")
    })
}

fn tsc_is_read_only(args: &[String]) -> bool {
    if only_flag_version_query(args) {
        return true;
    }
    if has_any(
        args,
        &["--init", "--clean", "--generatetrace", "--generatecpuprofile"],
    ) {
        return false;
    }
    let mut no_emit = false;
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let lower = arg.to_ascii_lowercase();
        if lower == "--noemit" {
            if iter.peek().is_some_and(|v| v.eq_ignore_ascii_case("false")) {
                return false;
            }
            no_emit = true;
        } else if let Some(value) = lower.strip_prefix("--noemit=") {
            if value == "false" {
                return false;
            }
            no_emit = true;
        }
    }
    no_emit
}

fn git_is_read_only(args: &[String]) -> bool {
    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        if !arg.starts_with('-') {
            break;
        }
        match arg.as_str() {
            "-C" => i += 2,
            "--no-pager" | "-P" | "--no-optional-locks" | "--bare" | "--no-replace-objects"
            | "--literal-pathspecs" => i += 1,
            "--version" | "--help" => return args.len() == i + 1,
            a if a.starts_with("--git-dir=") || a.starts_with("--work-tree=") => i += 1,
            _ => return false,
        }
    }
    let Some(sub) = args.get(i) else {
        return false;
    };
    let rest = &args[i + 1..];
    if has_any(
        rest,
        &[
            "--output",
            "--ext-diff",
            "--exec",
            "--upload-pack",
            "--open-files-in-pager",
        ],
    ) {
        return false;
    }
    match sub.as_str() {
        "grep" => !rest.iter().any(|a| a.starts_with("-O")),
        "status" | "diff" | "log" | "show" | "blame" | "annotate" | "rev-parse" | "ls-files"
        | "ls-tree" | "describe" | "shortlog" | "cat-file" | "merge-base" | "name-rev"
        | "for-each-ref" | "count-objects" | "whatchanged" | "rev-list" | "show-ref"
        | "show-branch" | "check-ignore" | "check-attr" | "var" | "help" | "version"
        | "diff-tree" | "diff-index" | "diff-files" | "range-diff" | "cherry" => true,
        "branch" => {
            let listing = has_any(rest, &["-l", "--list", "--contains", "--merged", "--no-merged", "--points-at"]);
            rest.iter().all(|a| {
                matches!(
                    a.as_str(),
                    "-a" | "--all"
                        | "-r"
                        | "--remotes"
                        | "-l"
                        | "--list"
                        | "-v"
                        | "-vv"
                        | "--verbose"
                        | "--show-current"
                        | "--merged"
                        | "--no-merged"
                        | "--contains"
                        | "--no-contains"
                        | "--points-at"
                        | "--no-color"
                        | "--color"
                        | "--sort"
                ) || a.starts_with("--sort=")
                    || a.starts_with("--format=")
                    || (listing && !a.starts_with('-'))
            })
        }
        "tag" => {
            rest.is_empty()
                || (has_any(rest, &["-l", "--list", "--contains", "--points-at", "--merged"])
                    && !has_any(rest, &["-d", "--delete", "-a", "-s", "-u", "-f", "--force", "-m"]))
        }
        "remote" => {
            rest.is_empty()
                || rest.iter().all(|a| a == "-v" || a == "--verbose")
                || matches!(rest.first().map(String::as_str), Some("show" | "get-url"))
        }
        "stash" => matches!(rest.first().map(String::as_str), Some("list" | "show")),
        "worktree" => matches!(rest.first().map(String::as_str), Some("list")),
        "notes" => matches!(rest.first().map(String::as_str), Some("list" | "show")),
        "config" => {
            has_any(rest, &["--get", "--get-all", "--get-regexp", "--list", "-l", "--show-origin"])
                && !has_any(rest, &["--add", "--unset", "--unset-all", "--replace-all", "--edit", "-e", "--rename-section", "--remove-section"])
        }
        "reflog" => {
            rest.is_empty()
                || matches!(rest.first().map(String::as_str), Some("show"))
                || rest.iter().all(|a| a.starts_with('-'))
        }
        "symbolic-ref" => rest.len() == 1 || (rest.len() == 2 && rest[0] == "--short"),
        _ => false,
    }
}

fn cargo_is_read_only(args: &[String]) -> bool {
    if only_version_query(args) {
        return true;
    }
    if has_any(args, &["--config"]) || args.iter().any(|a| a.starts_with("-Z")) {
        return false;
    }
    let sub = args.iter().find(|a| !a.starts_with('-') && !a.starts_with('+'));
    let Some(sub) = sub else {
        return false;
    };
    match sub.as_str() {
        "check" | "metadata" | "tree" | "locate-project" | "verify-project" | "pkgid"
        | "read-manifest" | "version" | "help" | "audit" | "outdated" => true,
        "clippy" => !has_any(args, &["--fix", "--allow-dirty", "--allow-staged"]),
        "fmt" => has_any(args, &["--check"]),
        _ => false,
    }
}

fn node_pm_is_read_only(args: &[String]) -> bool {
    if only_version_query(args) {
        return true;
    }
    match args.first().map(|s| s.to_ascii_lowercase()) {
        Some(sub) => matches!(
            sub.as_str(),
            "ls" | "list" | "ll" | "la" | "outdated" | "view" | "info" | "show" | "why" | "explain"
                | "audit" | "help" | "bin" | "root" | "prefix"
        ) && !has_any(args, &["--fix", "fix"]),
        None => false,
    }
}

fn js_runner_is_read_only(args: &[String]) -> bool {
    let mut rest = args;
    while let Some(first) = rest.first() {
        if !first.starts_with('-') {
            break;
        }
        let lower = first.to_ascii_lowercase();
        if matches!(lower.as_str(), "-p" | "--package" | "-c" | "--call")
            || lower.starts_with("--package=")
            || lower.starts_with("--call=")
        {
            return false;
        }
        rest = &rest[1..];
    }
    let Some(tool) = rest.first() else {
        return false;
    };
    if tool.contains(['/', '\\']) {
        return false;
    }
    let tool_args = &rest[1..];
    match program_basename(tool).as_str() {
        "tsc" | "vue-tsc" => tsc_is_read_only(tool_args),
        "eslint" => !has_any(
            tool_args,
            &["--fix", "--fix-type", "-o", "--output-file", "--init"],
        ),
        "oxlint" => !has_any(
            tool_args,
            &[
                "--fix",
                "--fix-suggestions",
                "--fix-dangerously",
                "--init",
                "-o",
                "--output-file",
            ],
        ),
        "biome" => {
            matches!(
                tool_args.first().map(|s| s.to_ascii_lowercase()).as_deref(),
                Some("check" | "lint" | "format" | "ci" | "version" | "rage" | "explain")
            ) && !has_any(
                tool_args,
                &["--write", "--apply", "--apply-unsafe", "--fix", "--unsafe"],
            )
        }
        "prettier" => {
            has_any(tool_args, &["--check", "-c", "--list-different", "-l"])
                && !has_any(tool_args, &["--write", "-w"])
        }
        _ => false,
    }
}

fn tool_verdict(program: &str, args: &[String]) -> Verdict {
    let checked = match program {
        "ls" | "dir" | "cat" | "type" | "head" | "tail" | "wc" | "more" | "stat" | "du" | "df"
        | "pwd" | "cd" | "chdir" | "pushd" | "popd" | "echo" | "printf" | "which" | "where"
        | "whereis"
        | "whoami" | "uname" | "cut" | "nl" | "od" | "hexdump" | "strings" | "realpath"
        | "readlink" | "basename" | "dirname" | "true" | "false" | "test" | "[" | "cmp"
        | "diff" | "fc" | "comm" | "id" | "ver" | "vol" | "column" | "jq" | "rev" | "tac"
        | "md5sum" | "sha1sum" | "sha256sum" | "systeminfo" | "tasklist" | "ps" | "grep"
        | "egrep" | "fgrep" | "findstr" | "tokei" | "printenv" => return Verdict::Plain,
        "less" => less_is_read_only(args),
        "file" => !args.iter().any(|a| a == "-C" || a == "--compile"),
        "date" => date_is_read_only(args),
        "hostname" => hostname_is_read_only(args),
        "uniq" => {
            positional_count(args, &["-f", "-s", "-w", "--skip-fields", "--skip-chars", "--check-chars"]) <= 1
        }
        "xxd" => {
            positional_count(
                args,
                &["-c", "-g", "-l", "-o", "-s", "-n", "-cols", "-groupsize", "-len", "-seek", "-name"],
            ) <= 1
        }
        "certutil" => certutil_is_read_only(args),
        "wsl" => wsl_is_read_only(args),
        "sort" => {
            !has_any(args, &["--output", "/o", "/output", "--compress-program"])
                && !short_cluster_has(args, 'o')
        }
        "tree" => !has_any(args, &["-o"]) && !args.iter().any(|a| a == "-R"),
        "rg" => !has_any(
            args,
            &["--pre", "--pre-glob", "--search-zip", "-z", "--hostname-bin"],
        ),
        "ag" | "ack" => !has_any(args, &["--pager"]),
        "find" => !has_any(
            args,
            &["-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf", "-fls"],
        ),
        "fd" | "fdfind" => !has_any(args, &["-x", "--exec", "-X", "--exec-batch"]),
        "cloc" => !has_any(
            args,
            &[
                "--report-file",
                "--out",
                "--ignored",
                "--counted",
                "--categorized",
                "--found",
                "--unique",
                "--sql",
                "--write-lang-def",
                "--write-lang-def-incl-dup",
                "--strip-comments",
                "--strip-code",
                "--diff-alignment",
            ],
        ),
        "scc" => !has_any(args, &["-o", "--output", "--format-multi"]),
        "env" | "set" => args.is_empty(),
        "git" => git_is_read_only(args),
        "cargo" => cargo_is_read_only(args),
        "rustc" | "node" | "python" | "python3" | "py" | "java" | "javac" | "ruby" | "php"
        | "gcc" | "clang" | "make" | "cmake" => only_flag_version_query(args),
        "rustup" | "deno" | "bun" | "dotnet" | "pip" | "pip3" | "uv" | "poetry" | "go" => {
            only_version_query(args)
                || match program {
                    "go" => matches!(args.first().map(String::as_str), Some("vet" | "list" | "version" | "env"))
                        && !has_any(args, &["-w", "-u", "-vettool", "-toolexec", "-exec"]),
                    "dotnet" => matches!(args.first().map(String::as_str), Some("--info" | "--list-sdks" | "--list-runtimes")),
                    "rustup" => matches!(args.first().map(String::as_str), Some("show" | "which"))
                        || (args.first().map(String::as_str) == Some("toolchain")
                            && args.get(1).map(String::as_str) == Some("list")),
                    "pip" | "pip3" => matches!(args.first().map(String::as_str), Some("list" | "show" | "freeze" | "check")),
                    _ => false,
                }
        }
        "npm" | "pnpm" | "yarn" => node_pm_is_read_only(args),
        "npx" | "bunx" | "pnpx" => js_runner_is_read_only(args),
        "tsc" | "vue-tsc" => tsc_is_read_only(args),
        _ => return Verdict::Unknown,
    };
    Verdict::Checked(checked)
}

fn writes_second_positional(program: &str) -> bool {
    matches!(program, "uniq" | "xxd")
}

fn powershell_cmdlet_is_read_only(name: &str) -> bool {
    matches!(
        name,
        "get-childitem"
            | "gci"
            | "ls"
            | "dir"
            | "get-content"
            | "gc"
            | "cat"
            | "type"
            | "select-string"
            | "sls"
            | "get-location"
            | "gl"
            | "pwd"
            | "test-path"
            | "resolve-path"
            | "rvpa"
            | "get-item"
            | "gi"
            | "get-itemproperty"
            | "gp"
            | "measure-object"
            | "measure"
            | "select-object"
            | "select"
            | "where-object"
            | "where"
            | "sort-object"
            | "sort"
            | "group-object"
            | "group"
            | "format-table"
            | "ft"
            | "format-list"
            | "fl"
            | "format-wide"
            | "fw"
            | "out-string"
            | "out-host"
            | "out-null"
            | "write-output"
            | "echo"
            | "write-host"
            | "get-date"
            | "get-command"
            | "gcm"
            | "get-help"
            | "get-process"
            | "gps"
            | "ps"
            | "get-service"
            | "gsv"
            | "get-filehash"
            | "get-acl"
            | "get-psdrive"
            | "get-alias"
            | "gal"
            | "get-module"
            | "compare-object"
            | "compare"
            | "convertto-json"
            | "convertfrom-json"
            | "get-member"
            | "gm"
            | "split-path"
            | "join-path"
            | "get-unique"
            | "set-location"
            | "sl"
            | "cd"
            | "chdir"
            | "push-location"
            | "pushd"
            | "pop-location"
            | "popd"
    )
}

fn segment_is_read_only(segment: &Segment, dialect: Dialect) -> bool {
    let words = tokenize(&segment.text, dialect);
    let Some(first) = words.first() else {
        return true;
    };
    if !program_path_is_trusted(&first.text) {
        return false;
    }
    if dialect == Dialect::Cmd && cmd_builtin_prefix(&first.text).is_some() {
        return false;
    }
    let program = program_basename(&first.text);
    let args: Vec<String> = words[1..].iter().map(|w| w.text.clone()).collect();
    if dialect == Dialect::PowerShell {
        if program.starts_with('$') || program.starts_with('[') || program.starts_with('(') {
            return false;
        }
        if powershell_cmdlet_is_read_only(&program) {
            return true;
        }
    }
    match tool_verdict(&program, &args) {
        Verdict::Plain => true,
        Verdict::Checked(read_only) => {
            read_only
                && !segment.expands_variables
                && !words[1..].iter().any(|w| w.leading_glob)
                && !(writes_second_positional(&program) && words[1..].iter().any(|w| w.glob))
        }
        Verdict::Unknown => false,
    }
}

pub fn is_read_only_command(command: &str, powershell: bool) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() || trimmed.len() > 8192 {
        return false;
    }
    let dialect = Dialect::of(powershell);
    let Some(segments) = split_segments(trimmed, dialect) else {
        return false;
    };
    !segments.is_empty() && segments.iter().all(|s| segment_is_read_only(s, dialect))
}

pub fn model_command_block_reason(command: &str, cwd: &std::path::Path) -> Option<String> {
    let mode = crate::agent::coding_mode::active_coding_mode();
    let profile = mode.resource_profile();
    if !profile.shell {
        return Some(format!("{} mode does not run commands", mode.label()));
    }
    if !profile.may_write && !is_read_only_command(command, false) {
        return Some(format!(
            "{} mode only runs read-only commands and this one is not",
            mode.label()
        ));
    }
    if super::SecurityPolicy::is_catastrophic_command(command) {
        return Some("the command is destructive and is never run".to_string());
    }
    let services = crate::services::try_get_services()?;
    let config = services.config();
    let policy = super::SecurityPolicy::from_config(&config.autonomy, cwd);
    policy
        .validate_command_execution(command, false)
        .err()
        .map(|reason| format!("the security policy refused it: {reason}"))
}
