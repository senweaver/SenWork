// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

const MAX_NESTING_DEPTH: usize = 4;
const MAX_SCAN_TEXTS: usize = 256;
const MAX_DERIVED_EXACT_CHARS: usize = 512;

const NEUTRAL_PROGRAMS: &[&str] = &[
    "cd",
    "pushd",
    "popd",
    "chdir",
    "pwd",
    "true",
    ":",
    "echo",
    "set-location",
    "sl",
    "push-location",
    "pop-location",
    "get-location",
    "write-output",
    "write-host",
    "out-null",
];

const SUBCOMMAND_TOOLS: &[&str] = &[
    "npm", "pnpm", "yarn", "bun", "cargo", "git", "go", "docker", "podman", "kubectl", "helm",
    "pip", "pip3", "uv", "poetry", "pdm", "conda", "make", "cmake", "dotnet", "gradle", "gradlew",
    "mvn", "mvnw", "terraform", "gh", "az", "aws", "gcloud", "rustup", "deno", "composer",
    "bundle", "rake", "rails", "mix", "flutter", "dart", "swift", "nx", "turbo", "lerna",
];

const RUNNER_SUBCOMMANDS: &[&str] = &["run", "exec", "x", "dlx", "compose", "workspace", "tool"];

const TWO_LEVEL_TOOLS: &[&str] = &["gh", "az", "aws", "gcloud"];

const INTERPRETERS: &[&str] = &[
    "python", "python3", "py", "node", "ruby", "perl", "php", "lua", "rscript", "julia", "tsx",
    "ts-node",
];

const PACKAGE_RUNNERS: &[&str] = &["npx", "pnpx", "bunx", "uvx", "pipx"];

const DANGEROUS_PROGRAMS: &[&str] = &[
    "rm", "rmdir", "del", "erase", "rd", "mv", "move", "cp", "copy", "xcopy", "robocopy", "dd",
    "mkfs", "format", "diskpart", "fdisk", "parted", "chmod", "chown", "chgrp", "chattr", "sudo",
    "su", "doas", "runas", "sh", "bash", "zsh", "fish", "dash", "ksh", "csh", "tcsh", "ash",
    "busybox", "cmd", "powershell", "pwsh", "eval", "exec", "source", ".", "xargs", "env",
    "nohup", "timeout", "nice", "time", "command", "builtin", "call", "start", "curl", "wget",
    "nc", "ncat", "netcat", "socat", "ssh", "scp", "sftp", "rsync", "ftp", "telnet", "kill",
    "killall", "pkill", "taskkill", "shutdown", "reboot", "halt", "poweroff", "reg", "regedit",
    "schtasks", "sc", "net", "netsh", "icacls", "takeown", "attrib", "cipher", "bcdedit",
    "vssadmin", "wmic", "mshta", "rundll32", "regsvr32", "certutil", "bitsadmin", "crontab",
    "at", "systemctl", "service", "launchctl", "mount", "umount", "truncate", "shred", "find",
    "tee", "ln", "install", "sed", "awk", "gawk", "tar", "unzip", "7z", "apt", "apt-get", "yum",
    "dnf", "pacman", "zypper", "brew", "choco", "winget", "scoop", "osascript", "open",
    "xdg-open", "iex", "invoke-expression", "invoke-command", "icm", "start-process", "saps",
    "remove-item", "ri", "move-item", "mi", "copy-item", "cpi", "set-content", "add-content",
    "ac", "out-file", "new-item", "ni", "clear-content", "clc", "rename-item", "rni", "ren",
    "rename", "invoke-webrequest", "iwr", "invoke-restmethod", "irm", "stop-process", "spps",
    "set-executionpolicy", "set-itemproperty", "sp", "new-itemproperty", "remove-itemproperty",
    "stop-computer", "restart-computer", "format-volume", "clear-disk", "remove-partition",
    "set-acl", "start-job", "invoke-item", "ii",
];

const POWERSHELL_ALIASES: &[(&str, &str)] = &[
    ("rm", "Remove-Item"),
    ("ri", "Remove-Item"),
    ("del", "Remove-Item"),
    ("erase", "Remove-Item"),
    ("rd", "Remove-Item"),
    ("rmdir", "Remove-Item"),
    ("mv", "Move-Item"),
    ("mi", "Move-Item"),
    ("move", "Move-Item"),
    ("cp", "Copy-Item"),
    ("cpi", "Copy-Item"),
    ("copy", "Copy-Item"),
    ("iex", "Invoke-Expression"),
    ("icm", "Invoke-Command"),
    ("iwr", "Invoke-WebRequest"),
    ("curl", "Invoke-WebRequest"),
    ("wget", "Invoke-WebRequest"),
    ("irm", "Invoke-RestMethod"),
    ("saps", "Start-Process"),
    ("start", "Start-Process"),
    ("kill", "Stop-Process"),
    ("spps", "Stop-Process"),
    ("sc", "Set-Content"),
    ("ac", "Add-Content"),
    ("ni", "New-Item"),
    ("ren", "Rename-Item"),
    ("rni", "Rename-Item"),
    ("ii", "Invoke-Item"),
    ("gci", "Get-ChildItem"),
    ("ls", "Get-ChildItem"),
    ("dir", "Get-ChildItem"),
    ("cat", "Get-Content"),
    ("gc", "Get-Content"),
    ("type", "Get-Content"),
    ("cd", "Set-Location"),
    ("sl", "Set-Location"),
    ("echo", "Write-Output"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    Posix,
    Cmd,
    PowerShell,
}

impl Dialect {
    pub(super) fn for_tool(tool_name: &str) -> Self {
        if tool_name.eq_ignore_ascii_case("powershell") {
            Self::PowerShell
        } else if cfg!(windows) {
            Self::Cmd
        } else {
            Self::Posix
        }
    }

    pub(super) fn case_insensitive(self) -> bool {
        !matches!(self, Self::Posix)
    }

    fn escape_char(self) -> char {
        match self {
            Self::Posix => '\\',
            Self::Cmd => '^',
            Self::PowerShell => '`',
        }
    }

    fn has_single_quotes(self) -> bool {
        !matches!(self, Self::Cmd)
    }
}

#[derive(Debug, Clone)]
pub(super) struct Segment {
    words: Vec<String>,
    text: String,
    dynamic: bool,
    unsafe_redirect: bool,
    dialect: Dialect,
}

impl Segment {
    fn program(&self) -> String {
        self.words
            .first()
            .map(|word| program_name(word, self.dialect))
            .unwrap_or_default()
    }

    fn env_prefixed(&self) -> bool {
        self.dialect == Dialect::Posix
            && self.words.first().is_some_and(|word| is_env_assignment(word))
    }

    pub(super) fn is_neutral(&self) -> bool {
        !self.dynamic
            && !self.unsafe_redirect
            && !self.env_prefixed()
            && NEUTRAL_PROGRAMS.contains(&self.program().as_str())
    }

    fn allows_loose_match(&self) -> bool {
        !self.dynamic && !self.unsafe_redirect
    }

    fn is_flag(&self, word: &str) -> bool {
        word.starts_with('-') || (self.dialect == Dialect::Cmd && word.starts_with('/'))
    }

    pub(super) fn derive_pattern(&self) -> Option<String> {
        if self.is_neutral() {
            return None;
        }
        let exact = (self.text.chars().count() <= MAX_DERIVED_EXACT_CHARS).then(|| self.text.clone());
        if !self.allows_loose_match() || self.env_prefixed() {
            return exact;
        }
        let program = self.program();
        if program.is_empty() {
            return None;
        }
        if DANGEROUS_PROGRAMS.contains(&program.as_str())
            || crate::security::permissions::is_dangerous_command(&self.text)
        {
            return exact;
        }
        let width = if SUBCOMMAND_TOOLS.contains(&program.as_str()) {
            match self.words.get(1) {
                Some(sub) if !self.is_flag(sub) => {
                    let sub_lower = unquote(sub, self.dialect).to_ascii_lowercase();
                    let third_word = self.words.get(2).is_some_and(|w| !self.is_flag(w));
                    if third_word
                        && (RUNNER_SUBCOMMANDS.contains(&sub_lower.as_str())
                            || TWO_LEVEL_TOOLS.contains(&program.as_str()))
                    {
                        3
                    } else {
                        2
                    }
                }
                _ => return exact,
            }
        } else if INTERPRETERS.contains(&program.as_str()) {
            match self.words.get(1).map(|w| unquote(w, self.dialect)) {
                Some(flag) if flag == "-m" && self.words.get(2).is_some() => 3,
                Some(arg) if !arg.starts_with('-') => 2,
                _ => return exact,
            }
        } else if PACKAGE_RUNNERS.contains(&program.as_str()) {
            match self.words.get(1) {
                Some(package) if !self.is_flag(package) => 2,
                _ => return exact,
            }
        } else {
            1
        };
        let width = width.min(self.words.len());
        Some(format!("{}:*", self.words[..width].join(" ")))
    }

    fn lenient_variants(&self) -> Vec<String> {
        let mut out = Vec::new();
        let start = wrapper_offset(&self.words, self.dialect);
        let stripped = &self.words[start..];
        if start > 0 && !stripped.is_empty() {
            out.push(stripped.join(" "));
        }
        if self.dialect == Dialect::PowerShell {
            if let Some(first) = stripped.first() {
                let lower = program_name(first, self.dialect);
                if let Some((_, canonical)) = POWERSHELL_ALIASES.iter().find(|(alias, _)| *alias == lower) {
                    let mut words = vec![(*canonical).to_string()];
                    words.extend(stripped[1..].iter().cloned());
                    out.push(words.join(" "));
                }
            }
        }
        if self.dialect == Dialect::Cmd && self.text.contains('^') {
            out.push(self.text.replace('^', ""));
        }
        out
    }

    fn inner_commands(&self) -> Vec<(String, Dialect)> {
        let start = wrapper_offset(&self.words, self.dialect);
        let words = &self.words[start..];
        let Some(first) = words.first() else {
            return Vec::new();
        };
        let program = program_name(first, self.dialect);
        let rest_joined = |from: usize, dialect: Dialect| -> Option<(String, Dialect)> {
            let rest = words.get(from..)?;
            if rest.is_empty() {
                return None;
            }
            let joined = if rest.len() == 1 {
                unquote(&rest[0], self.dialect)
            } else {
                rest.join(" ")
            };
            (!joined.trim().is_empty()).then_some((joined, dialect))
        };
        match program.as_str() {
            "bash" | "sh" | "zsh" | "dash" | "ksh" | "ash" | "fish" | "busybox" => words
                .iter()
                .enumerate()
                .skip(1)
                .find(|(_, w)| w.starts_with('-') && !w.starts_with("--") && w.contains('c'))
                .and_then(|(idx, _)| words.get(idx + 1))
                .map(|cmd| vec![(unquote(cmd, self.dialect), Dialect::Posix)])
                .unwrap_or_default(),
            "cmd" => words
                .iter()
                .position(|w| {
                    let lower = w.to_ascii_lowercase();
                    lower == "/c" || lower == "/k"
                })
                .and_then(|idx| rest_joined(idx + 1, Dialect::Cmd))
                .into_iter()
                .collect(),
            "powershell" | "pwsh" => words
                .iter()
                .position(|w| {
                    let lower = w.to_ascii_lowercase();
                    lower.len() >= 2 && "-command".starts_with(lower.as_str())
                })
                .and_then(|idx| rest_joined(idx + 1, Dialect::PowerShell))
                .into_iter()
                .collect(),
            "eval" => rest_joined(1, self.dialect).into_iter().collect(),
            "iex" | "invoke-expression" => rest_joined(1, Dialect::PowerShell).into_iter().collect(),
            _ => Vec::new(),
        }
    }
}

pub(super) struct ShellAnalysis {
    pub(super) segments: Vec<Segment>,
    pub(super) scan_texts: Vec<String>,
}

pub(super) fn analyze(command: &str, dialect: Dialect) -> ShellAnalysis {
    let parsed = parse(command, dialect);
    let mut scan_texts = Vec::new();
    collect_scan_texts(&parsed, 0, &mut scan_texts);
    ShellAnalysis {
        segments: parsed.segments,
        scan_texts,
    }
}

struct ParsedCommand {
    segments: Vec<Segment>,
    nested: Vec<(String, Dialect)>,
}

fn parse(command: &str, dialect: Dialect) -> ParsedCommand {
    let chars: Vec<char> = command.chars().collect();
    Parser::new(&chars, dialect).run()
}

fn collect_scan_texts(parsed: &ParsedCommand, depth: usize, out: &mut Vec<String>) {
    for segment in &parsed.segments {
        if out.len() >= MAX_SCAN_TEXTS {
            return;
        }
        push_unique(out, segment.text.clone());
        for variant in segment.lenient_variants() {
            push_unique(out, variant);
        }
        if depth < MAX_NESTING_DEPTH {
            for (inner, inner_dialect) in segment.inner_commands() {
                collect_scan_texts(&parse(&inner, inner_dialect), depth + 1, out);
            }
        }
    }
    if depth < MAX_NESTING_DEPTH {
        for (inner, inner_dialect) in &parsed.nested {
            if out.len() >= MAX_SCAN_TEXTS {
                return;
            }
            collect_scan_texts(&parse(inner, *inner_dialect), depth + 1, out);
        }
    }
}

fn push_unique(out: &mut Vec<String>, text: String) {
    if !text.is_empty() && !out.iter().any(|existing| *existing == text) {
        out.push(text);
    }
}

#[derive(Default)]
struct SegmentBuilder {
    words: Vec<String>,
    current: String,
    dynamic: bool,
    unsafe_redirect: bool,
}

impl SegmentBuilder {
    fn end_word(&mut self) {
        if !self.current.is_empty() {
            self.words.push(std::mem::take(&mut self.current));
        }
    }

    fn is_blank(&self) -> bool {
        self.words.is_empty() && self.current.is_empty()
    }
}

struct Parser<'a> {
    chars: &'a [char],
    i: usize,
    dialect: Dialect,
    seg: SegmentBuilder,
    segments: Vec<Segment>,
    nested: Vec<(String, Dialect)>,
    heredocs: Vec<(String, bool)>,
}

impl<'a> Parser<'a> {
    fn new(chars: &'a [char], dialect: Dialect) -> Self {
        Self {
            chars,
            i: 0,
            dialect,
            seg: SegmentBuilder::default(),
            segments: Vec::new(),
            nested: Vec::new(),
            heredocs: Vec::new(),
        }
    }

    fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.i + offset).copied()
    }

    fn opens_command_brace(&self) -> bool {
        self.peek(1) == Some('{')
            && self
                .peek(2)
                .is_some_and(|after| after.is_whitespace() || after == '|')
    }

    fn opens_shell_expansion(&self) -> bool {
        matches!(self.peek(1), Some('\'' | '"')) || self.opens_command_brace()
    }

    fn run(mut self) -> ParsedCommand {
        let escape = self.dialect.escape_char();
        while self.i < self.chars.len() {
            let c = self.chars[self.i];
            if c == escape {
                self.escape();
                continue;
            }
            match c {
                ' ' | '\t' => {
                    self.seg.end_word();
                    self.i += 1;
                }
                '\n' | '\r' => self.newline(),
                ';' => {
                    self.finish_segment();
                    self.i += 1;
                }
                '&' => self.ampersand(),
                '|' => {
                    let step = if matches!(self.peek(1), Some('|') | Some('&')) { 2 } else { 1 };
                    self.finish_segment();
                    self.i += step;
                }
                '>' | '<' => self.angle(),
                '"' => self.double_quoted(),
                '\'' if self.dialect.has_single_quotes() => self.single_quoted(),
                '$' if self.peek(1) == Some('(') => self.substitution(1, '(', ')'),
                '$' if self.dialect == Dialect::Posix && self.opens_shell_expansion() => {
                    self.seg.dynamic = true;
                    self.seg.current.push(c);
                    self.i += 1;
                }
                '`' if self.dialect == Dialect::Posix => self.backtick(),
                '(' => self.substitution(0, '(', ')'),
                '{' if self.dialect == Dialect::PowerShell => self.substitution(0, '{', '}'),
                '{' if self.dialect == Dialect::Posix
                    && self.seg.is_blank()
                    && self.peek(1).is_some_and(char::is_whitespace) =>
                {
                    self.substitution(0, '{', '}')
                }
                ')' | '`' => {
                    self.seg.dynamic = true;
                    self.seg.current.push(c);
                    self.i += 1;
                }
                '%' if self.dialect == Dialect::Cmd => {
                    self.seg.dynamic = true;
                    self.seg.current.push(c);
                    self.i += 1;
                }
                _ => {
                    self.seg.current.push(c);
                    self.i += 1;
                }
            }
        }
        self.finish_segment();
        ParsedCommand {
            segments: self.segments,
            nested: self.nested,
        }
    }

    fn finish_segment(&mut self) {
        self.seg.end_word();
        let builder = std::mem::take(&mut self.seg);
        if builder.words.is_empty() {
            return;
        }
        let text = builder.words.join(" ");
        self.segments.push(Segment {
            words: builder.words,
            text,
            dynamic: builder.dynamic,
            unsafe_redirect: builder.unsafe_redirect,
            dialect: self.dialect,
        });
    }

    fn escape(&mut self) {
        let c = self.chars[self.i];
        match self.peek(1) {
            Some('\n') => self.i += 2,
            Some('\r') => {
                self.i += 2;
                if self.peek(0) == Some('\n') {
                    self.i += 1;
                }
            }
            Some(next) => {
                if is_operator_char(next) {
                    self.seg.dynamic = true;
                }
                self.seg.current.push(c);
                self.seg.current.push(next);
                self.i += 2;
            }
            None => {
                self.seg.current.push(c);
                self.i += 1;
            }
        }
    }

    fn newline(&mut self) {
        let c = self.chars[self.i];
        self.i += 1;
        if c == '\r' && self.peek(0) == Some('\n') {
            self.i += 1;
        }
        if !self.heredocs.is_empty() {
            let body = self.read_heredoc_bodies();
            if !body.is_empty() {
                self.seg.end_word();
                self.seg.words.push(body.clone());
                self.seg.dynamic = true;
                self.nested.push((body, self.dialect));
            }
        }
        self.finish_segment();
    }

    fn read_heredoc_bodies(&mut self) -> String {
        let pending = std::mem::take(&mut self.heredocs);
        let mut body = String::new();
        for (delimiter, strip_tabs) in pending {
            while self.i < self.chars.len() {
                let start = self.i;
                while self.i < self.chars.len() && self.chars[self.i] != '\n' {
                    self.i += 1;
                }
                let line: String = self.chars[start..self.i].iter().collect();
                if self.i < self.chars.len() {
                    self.i += 1;
                }
                let line = line.trim_end_matches('\r');
                let candidate = if strip_tabs { line.trim_start_matches('\t') } else { line };
                if candidate == delimiter {
                    break;
                }
                body.push_str(line);
                body.push('\n');
            }
        }
        body
    }

    fn ampersand(&mut self) {
        match self.peek(1) {
            Some('&') => {
                self.finish_segment();
                self.i += 2;
            }
            Some('>') if self.dialect == Dialect::Posix => self.redirection(),
            _ => {
                if self.dialect == Dialect::PowerShell && self.seg.is_blank() {
                    self.seg.dynamic = true;
                    self.seg.current.push('&');
                    self.seg.end_word();
                } else {
                    self.finish_segment();
                }
                self.i += 1;
            }
        }
    }

    fn angle(&mut self) {
        if self.dialect == Dialect::Posix && self.peek(1) == Some('(') {
            self.substitution(1, '(', ')');
            return;
        }
        self.redirection();
    }

    fn redirection(&mut self) {
        let fd_like = !self.seg.current.is_empty()
            && (self.seg.current.chars().all(|ch| ch.is_ascii_digit())
                || (self.dialect == Dialect::PowerShell && self.seg.current == "*"));
        let fd = if fd_like {
            std::mem::take(&mut self.seg.current)
        } else {
            self.seg.end_word();
            String::new()
        };
        let first = self.chars[self.i];
        let mut op = String::from(first);
        self.i += 1;
        match first {
            '&' => {
                for _ in 0..2 {
                    if self.peek(0) == Some('>') {
                        op.push('>');
                        self.i += 1;
                    }
                }
            }
            '>' => {
                if self.peek(0) == Some('>') {
                    op.push('>');
                    self.i += 1;
                }
                if let Some(next @ ('&' | '|')) = self.peek(0) {
                    op.push(next);
                    self.i += 1;
                }
            }
            _ => match self.peek(0) {
                Some('<') => {
                    op.push('<');
                    self.i += 1;
                    match self.peek(0) {
                        Some('<') => {
                            op.push('<');
                            self.i += 1;
                        }
                        Some('-') => {
                            op.push('-');
                            self.i += 1;
                        }
                        _ => {}
                    }
                }
                Some(next @ ('&' | '>')) => {
                    op.push(next);
                    self.i += 1;
                }
                _ => {}
            },
        }
        while matches!(self.peek(0), Some(' ') | Some('\t')) {
            self.i += 1;
        }
        let target = self.read_word();
        let target_plain = unquote(&target, self.dialect).to_ascii_lowercase();
        if (op == "<<" || op == "<<-") && !target_plain.is_empty() {
            self.heredocs.push((unquote(&target, self.dialect), op == "<<-"));
            self.seg.dynamic = true;
            self.seg.words.push(format!("{fd}{op}{target}"));
            return;
        }
        let duplicates_fd = op.ends_with('&')
            && (target_plain == "-"
                || (!target_plain.is_empty() && target_plain.chars().all(|ch| ch.is_ascii_digit())));
        let reads_input = op.starts_with('<') && op != "<>";
        let discards = op.contains('>') && is_null_device(&target_plain);
        if duplicates_fd || reads_input || discards {
            return;
        }
        self.seg.unsafe_redirect = true;
        self.seg.words.push(format!("{fd}{op}{target}"));
    }

    fn read_word(&mut self) -> String {
        let escape = self.dialect.escape_char();
        let mut word = String::new();
        while let Some(c) = self.peek(0) {
            if c == escape {
                word.push(c);
                self.i += 1;
                if let Some(next) = self.peek(0) {
                    word.push(next);
                    self.i += 1;
                }
                continue;
            }
            if c == '"' || (c == '\'' && self.dialect.has_single_quotes()) {
                let end = quote_end(self.chars, self.i, c, self.dialect);
                word.extend(self.chars[self.i..end].iter());
                self.i = end;
                continue;
            }
            if c.is_whitespace() || matches!(c, ';' | '|' | '&' | '<' | '>' | '(' | ')') {
                break;
            }
            word.push(c);
            self.i += 1;
        }
        word
    }

    fn double_quoted(&mut self) {
        let start = self.i;
        self.i += 1;
        let mut closed = false;
        while self.i < self.chars.len() {
            let c = self.chars[self.i];
            match c {
                '"' => {
                    self.i += 1;
                    closed = true;
                    break;
                }
                '\\' if self.dialect == Dialect::Posix => self.i += 2,
                '`' if self.dialect == Dialect::PowerShell => self.i += 2,
                '`' if self.dialect == Dialect::Posix => {
                    let (inner, end) = extract_backtick(self.chars, self.i);
                    self.push_nested(inner, self.dialect);
                    self.seg.dynamic = true;
                    self.i = end;
                }
                '$' if self.peek(1) == Some('(') => {
                    let (inner, end) = extract_balanced(self.chars, self.i + 1, '(', ')', self.dialect);
                    self.push_nested(inner, self.dialect);
                    self.seg.dynamic = true;
                    self.i = end;
                }
                '$' if self.dialect == Dialect::Posix && self.opens_command_brace() => {
                    self.seg.dynamic = true;
                    self.i += 1;
                }
                '`' | '%' => {
                    if c == '`' || self.dialect == Dialect::Cmd {
                        self.seg.dynamic = true;
                    }
                    self.i += 1;
                }
                _ => self.i += 1,
            }
        }
        if !closed {
            self.seg.dynamic = true;
        }
        let end = self.i.min(self.chars.len());
        self.i = end;
        self.seg.current.extend(self.chars[start..end].iter());
    }

    fn single_quoted(&mut self) {
        let start = self.i;
        self.i += 1;
        let mut closed = false;
        while self.i < self.chars.len() {
            let c = self.chars[self.i];
            self.i += 1;
            if c == '\'' {
                closed = true;
                break;
            }
        }
        if !closed {
            self.seg.dynamic = true;
        }
        self.seg.current.extend(self.chars[start..self.i].iter());
    }

    fn substitution(&mut self, offset: usize, open: char, close: char) {
        let start = self.i;
        let (inner, end) = extract_balanced(self.chars, self.i + offset, open, close, self.dialect);
        self.push_nested(inner, self.dialect);
        self.seg.dynamic = true;
        self.seg.current.extend(self.chars[start..end].iter());
        self.i = end;
    }

    fn backtick(&mut self) {
        let start = self.i;
        let (inner, end) = extract_backtick(self.chars, self.i);
        self.push_nested(inner, Dialect::Posix);
        self.seg.dynamic = true;
        self.seg.current.extend(self.chars[start..end].iter());
        self.i = end;
    }

    fn push_nested(&mut self, inner: String, dialect: Dialect) {
        if !inner.trim().is_empty() {
            self.nested.push((inner, dialect));
        }
    }
}

fn is_operator_char(c: char) -> bool {
    matches!(
        c,
        '&' | '|' | ';' | '<' | '>' | '(' | ')' | '{' | '}' | '`' | '$' | '%' | '\n' | '\r' | '\'' | '"'
    )
}

fn is_null_device(target: &str) -> bool {
    matches!(target, "/dev/null" | "nul" | "nul:" | "$null" | "\\\\.\\nul" | "//./nul")
}

fn quote_end(chars: &[char], start: usize, quote: char, dialect: Dialect) -> usize {
    let mut j = start + 1;
    while j < chars.len() {
        let c = chars[j];
        if c == quote {
            return j + 1;
        }
        let escapes_inside = quote == '"'
            && ((dialect == Dialect::Posix && c == '\\') || (dialect == Dialect::PowerShell && c == '`'));
        j += if escapes_inside { 2 } else { 1 };
    }
    chars.len()
}

fn extract_backtick(chars: &[char], start: usize) -> (String, usize) {
    let mut j = start + 1;
    while j < chars.len() {
        match chars[j] {
            '\\' => j += 2,
            '`' => return (chars[start + 1..j].iter().collect(), j + 1),
            _ => j += 1,
        }
    }
    let from = (start + 1).min(chars.len());
    (chars[from..].iter().collect(), chars.len())
}

fn extract_balanced(chars: &[char], open_idx: usize, open: char, close: char, dialect: Dialect) -> (String, usize) {
    let escape = dialect.escape_char();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut j = open_idx;
    while j < chars.len() {
        let c = chars[j];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if q == '"' && c == escape && dialect != Dialect::Cmd {
                j += 1;
            }
            j += 1;
            continue;
        }
        if c == escape {
            j += 2;
            continue;
        }
        if c == '"' || (c == '\'' && dialect.has_single_quotes()) {
            quote = Some(c);
        } else if c == open {
            depth += 1;
        } else if c == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                let from = (open_idx + 1).min(j);
                return (chars[from..j].iter().collect(), j + 1);
            }
        }
        j += 1;
    }
    let from = (open_idx + 1).min(chars.len());
    (chars[from..].iter().collect(), chars.len())
}

fn unquote(word: &str, dialect: Dialect) -> String {
    let escape = dialect.escape_char();
    let mut out = String::with_capacity(word.len());
    let mut chars = word.chars();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => out.push(c),
            None if c == '"' || (c == '\'' && dialect.has_single_quotes()) => quote = Some(c),
            None if c == escape => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            None => out.push(c),
        }
    }
    out
}

fn program_name(word: &str, dialect: Dialect) -> String {
    let unquoted = unquote(word, dialect);
    let base = unquoted.rsplit(['/', '\\']).next().unwrap_or(unquoted.as_str());
    let lower = base.to_ascii_lowercase();
    for ext in [".exe", ".cmd", ".bat", ".com", ".ps1"] {
        if let Some(stem) = lower.strip_suffix(ext) {
            if !stem.is_empty() {
                return stem.to_string();
            }
        }
    }
    lower
}

fn is_env_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    name.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn wrapper_offset(words: &[String], dialect: Dialect) -> usize {
    let mut idx = 0usize;
    while let Some(word) = words.get(idx) {
        if dialect == Dialect::Posix && is_env_assignment(word) {
            idx += 1;
            continue;
        }
        let program = program_name(word, dialect);
        let takes_value: &[&str] = match program.as_str() {
            "sudo" | "doas" => &["-u", "-g", "-C", "-D", "-p", "-r", "-t", "-U", "-h"],
            "env" => &["-u", "-C", "-S"],
            "nice" | "ionice" | "stdbuf" | "xargs" => &["-n", "-c", "-I", "-L", "-P", "-d", "-s", "-E"],
            "nohup" | "time" | "command" | "builtin" | "exec" | "call" | "start" | "timeout" => &[],
            _ => break,
        };
        idx += 1;
        while let Some(flag) = words.get(idx) {
            if program == "env" && is_env_assignment(flag) {
                idx += 1;
                continue;
            }
            let is_flag = flag.starts_with('-') || (dialect == Dialect::Cmd && flag.starts_with('/'));
            if !is_flag {
                break;
            }
            idx += if takes_value.contains(&flag.as_str()) { 2 } else { 1 };
        }
        if program == "timeout" {
            idx += 1;
        }
    }
    idx.min(words.len())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PatternKind {
    Any,
    Exact,
    Prefix,
}

#[derive(Debug, Clone)]
pub(super) struct ShellPattern {
    kind: PatternKind,
    text: String,
}

impl ShellPattern {
    pub(super) fn parse(raw: &str) -> Result<Self, String> {
        let normalized = normalize_pattern_text(raw);
        if normalized.is_empty() {
            return Err("command pattern must not be empty".to_string());
        }
        if normalized == "*" || normalized == ":*" {
            return Ok(Self {
                kind: PatternKind::Any,
                text: String::new(),
            });
        }
        if let Some(prefix) = normalized.strip_suffix(":*") {
            let prefix = prefix.trim_end();
            if prefix.is_empty() {
                return Ok(Self {
                    kind: PatternKind::Any,
                    text: String::new(),
                });
            }
            return Ok(Self {
                kind: PatternKind::Prefix,
                text: prefix.to_string(),
            });
        }
        Ok(Self {
            kind: PatternKind::Exact,
            text: normalized,
        })
    }

    pub(super) fn matches(&self, candidate: &str, case_insensitive: bool) -> bool {
        if self.kind == PatternKind::Any {
            return true;
        }
        let (pattern, text) = if case_insensitive {
            (self.text.to_lowercase(), candidate.to_lowercase())
        } else {
            (self.text.clone(), candidate.to_string())
        };
        match self.kind {
            PatternKind::Any => true,
            PatternKind::Exact => text == pattern,
            PatternKind::Prefix => {
                text == pattern
                    || (text.starts_with(pattern.as_str()) && text[pattern.len()..].starts_with(' '))
            }
        }
    }

    pub(super) fn matches_segment(&self, segment: &Segment, case_insensitive: bool) -> bool {
        if self.kind != PatternKind::Exact && !segment.allows_loose_match() {
            return false;
        }
        self.matches(&segment.text, case_insensitive)
    }
}

fn normalize_pattern_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut quote: Option<char> = None;
    let mut pending_space = false;
    for c in raw.trim().chars() {
        if let Some(q) = quote {
            out.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        if c.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
        }
        out.push(c);
    }
    out
}
