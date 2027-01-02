use std::path::{Path, PathBuf};

use crate::io_error::IoError;
use super::files;

const MOST_DEPTH: usize = 32;
const MOST_BYTES: usize = 64 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibLines {
    IncludeFiles,
    NameSections,
    ByWords,
}

impl LibLines {
    pub fn of(setting_commands: &[String]) -> LibLines {
        let Some(mode) = setting_commands.iter().find_map(|command| command.strip_prefix("set ngbehavior=")) else {
            return if setting_commands.is_empty() { LibLines::ByWords } else { LibLines::NameSections };
        };
        if mode.contains("ps") || mode.contains("lt") { LibLines::IncludeFiles } else { LibLines::NameSections }
    }
}

struct Inliner<'a> {
    base: Option<&'a Path>,
    lib_lines: LibLines,
    out: String,
    control: bool,
}

fn starts(line: &str, word: &str) -> bool {
    line.get(..word.len()).is_some_and(|head| head.eq_ignore_ascii_case(word))
}

fn after_word(text: &str) -> &str {
    text.trim_start_matches(|c: char| !c.is_whitespace()).trim_start()
}

fn inp_stripcomments_line(line: &str, inc: bool) -> &str {
    let bytes = line.as_bytes();
    let mut d = 0;
    if inc {
        let name = after_word(line);
        d = line.len() - if name.starts_with('$') { after_word(name) } else { name }.len();
    }
    while let Some(&c) = bytes.get(d) {
        d += 1;
        if matches!(c, b'"' | b'\'') {
            while bytes.get(d).is_some_and(|next| *next != c || bytes[d - 1] == b'\\') {
                d += 1;
            }
            d = bytes.len().min(d + 1);
            continue;
        }
        let next = bytes.get(d);
        if next == Some(&b';') {
            break;
        }
        if (c == b'$' && d >= 2 && matches!(bytes[d - 2], b' ' | b',' | b'\t')) || (c == b'/' && next == Some(&b'/')) {
            d -= 1;
            break;
        }
    }
    line[..d].trim_end_matches([' ', '\t'])
}

fn words(line: &str) -> Vec<String> {
    let mut rest = line.split_once(char::is_whitespace).map_or("", |(_, rest)| rest).trim_start();
    let mut words = Vec::new();
    while let Some(first) = rest.chars().next() {
        let quoted = matches!(first, '"' | '\'');
        let body = if quoted { &rest[1..] } else { rest };
        let end = body.find(|c: char| if quoted { c == first } else { c.is_whitespace() }).unwrap_or(body.len());
        words.push(body[..end].to_owned());
        rest = body[end..].trim_start_matches(|c: char| quoted && c == first).trim_start();
    }
    words
}

fn section<'t>(text: &'t str, name: &str) -> Option<Vec<&'t str>> {
    let mut lines = text.lines().enumerate().skip_while(|(at, line)| {
        let line = if *at == 0 { line.trim_start() } else { inp_stripcomments_line(line.trim_start(), false) };
        !(starts(line, ".lib") && matches!(words(line).as_slice(), [only] if only.eq_ignore_ascii_case(name)))
    });
    lines.next()?;
    Some(lines.map(|(_, line)| line).take_while(|line| !starts(line.trim_start(), ".endl")).collect())
}

// Forced by ngspice: it reads the comments of the netlist and of the first line of a file as words when it looks for sections.
impl Inliner<'_> {
    fn open(&self, name: &str, beside: Option<&Path>) -> Result<(PathBuf, String), IoError> {
        let path = Path::new(name);
        let places = if path.is_absolute() { vec![path.to_path_buf()] } else { beside.into_iter().chain(self.base).map(|folder| folder.join(path)).collect() };
        places
            .into_iter()
            .find_map(|place| files::read(&place).ok().map(|bytes| (place, String::from_utf8_lossy(&bytes).into_owned())))
            .ok_or_else(|| IoError::new(format!("Could not find include file {name}")))
    }

    fn line(&mut self, line: &str) -> Result<(), IoError> {
        if self.out.len() + line.len() > MOST_BYTES {
            return Err(IoError::new(format!("The circuit with its model files is larger than {} MB.", MOST_BYTES >> 20)));
        }
        self.out.push_str(line);
        self.out.push('\n');
        Ok(())
    }

    fn lines<'t>(&mut self, lines: impl Iterator<Item = &'t str>, beside: Option<&Path>, depth: usize, raw_lines: usize) -> Result<(), IoError> {
        if depth > MOST_DEPTH {
            return Err(IoError::new(format!("The model files include each other more than {MOST_DEPTH} levels deep.")));
        }
        let mut source_header = false;
        for (at, raw) in lines.enumerate() {
            let line = raw.trim_start();
            if starts(line, ".control") {
                self.control = true;
            } else if starts(line, ".endc") {
                self.control = false;
            }
            if self.control {
                self.line(raw)?;
                continue;
            }
            if depth > 0 {
                let skip_separator = source_header && line.trim_end() == "-";
                source_header = starts(line, "*SRC=");
                if skip_separator || line.trim_end().eq_ignore_ascii_case(".end") {
                    continue;
                }
                if line.split_ascii_whitespace().next().is_some_and(|word| word.eq_ignore_ascii_case(".model"))
                    && let Some((model, end)) = raw.trim_end().rsplit_once(')')
                    && end.eq_ignore_ascii_case(".ends")
                {
                    self.line(&format!("{model})"))?;
                    self.line(end)?;
                    continue;
                }
            }
            let (inc, lib) = (starts(line, ".inc"), starts(line, ".lib"));
            let named = match lib && self.lib_lines != LibLines::IncludeFiles {
                true if at < raw_lines && self.lib_lines == LibLines::NameSections => words(line),
                true => words(inp_stripcomments_line(line, false)),
                false if inc || lib => words(inp_stripcomments_line(line, true)),
                false => Vec::new(),
            };
            let wanted = match (lib, self.lib_lines, named.as_slice()) {
                (_, _, []) => None,
                (false, _, [file, ..]) | (true, LibLines::IncludeFiles, [file, ..]) | (true, LibLines::ByWords, [file]) => Some((file, None)),
                (true, _, [file, name, ..]) => Some((file, Some(name))),
                (true, LibLines::NameSections, [_]) => None,
            };
            let Some((file, name)) = wanted else {
                self.line(raw)?;
                continue;
            };
            let opened = self.open(file, beside);
            if opened.is_err() && self.lib_lines == LibLines::ByWords && name.is_none() && lib {
                self.line(raw)?;
                continue;
            }
            let (path, text) = opened?;
            self.line(&format!("*{line}"))?;
            match name {
                None => self.lines(text.lines(), path.parent(), depth + 1, usize::from(depth == 0))?,
                Some(name) => {
                    let found = section(&text, name).ok_or_else(|| IoError::new(format!("The library {file} has no section {name}")))?;
                    self.lines(found.into_iter(), path.parent(), depth + 1, 0)?;
                }
            }
        }
        Ok(())
    }
}

pub fn inline(netlist: &str, base: Option<&Path>, lib_lines: LibLines) -> Result<String, IoError> {
    let mut inliner = Inliner { base, lib_lines, out: String::with_capacity(netlist.len()), control: false };
    inliner.lines(netlist.lines(), None, 0, usize::MAX)?;
    Ok(inliner.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::simulator::ngspice::{Ngspice, Session};

    fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("kelvin-includes-{name}-{}", std::process::id()));
        for (file, text) in files {
            let path = folder.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        folder
    }

    fn circuit(text: &str) -> Vec<String> {
        text.lines().filter(|line| !line.starts_with('*')).map(str::to_owned).collect()
    }

    #[test]
    fn contract_inlining_gives_the_circuit_that_ngspice_would_read_and_ends_on_a_loop() {
        let base = folder("nested", &[("a.lib", ".include sub/b.lib\nr2 b 0 2\n.end\n"), ("sub/b.lib", ".inc 'c d.lib'\nr3 c 0 3\n"), ("sub/c d.lib", "r4 d 0 4\n"), ("s.lib", ".lib TT\nr5 e 0 5\n.endl\n.lib FF\nr5 e 0 6\n.endl\n")]);
        let deck = "title\n.INCLUDE \"a.lib\"\n.lib s.lib ff\n.control\n.include a.lib\n.endc\n.end";
        let text = inline(deck, Some(&base), LibLines::NameSections).unwrap();
        assert_eq!(circuit(&text), ["title", "r4 d 0 4", "r3 c 0 3", "r2 b 0 2", "r5 e 0 6", ".control", ".include a.lib", ".endc", ".end"]);
        let whole = inline("title\n.lib a.lib", Some(&base), LibLines::IncludeFiles).unwrap();
        assert_eq!(circuit(&whole), ["title", "r4 d 0 4", "r3 c 0 3", "r2 b 0 2"], "in PSpice and LTspice mode .lib is an include");
        assert!(inline("title\n.lib s.lib none", Some(&base), LibLines::NameSections).unwrap_err().message().contains("no section none"));

        let double = ".include grow.lib\n".repeat(2);
        let base = folder("loops", &[("self.lib", ".include self.lib\n"), ("grow.lib", &format!("{double}{}", "* 0123456789\n".repeat(100_000)))]);
        assert!(inline("title\n.include self.lib", Some(&base), LibLines::NameSections).unwrap_err().message().contains("levels deep"));
        assert!(inline("title\n.include grow.lib", Some(&base), LibLines::NameSections).is_err());
    }

    #[test]
    fn contract_comments_on_include_and_lib_lines_read_as_ngspice_reads_them() {
        let headers = [".lib TT", ".lib TT // typical", ".lib TT //typical", ".lib TT; typical", ".lib TT ;typical", ".lib TT $ typical", ".lib TT $typical", ".lib \"TT\" // typical", ".lib TT$typical", ".lib 'TT // typical'", ".lib TT typical"];
        let mut files: Vec<(String, String)> = headers.iter().enumerate().flat_map(|(at, header)| [(format!("{at}.lib"), format!("* models\n{header}\nr2 out 0 3k\n.endl\n")), (format!("first{at}.lib"), format!("{header}\nr2 out 0 3k\n.endl\n"))]).collect();
        files.push(("nested.lib".into(), ".lib OUTER // all\n.lib 1.lib TT // inner\n.endl\n".into()));
        files.push(("first.inc".into(), ".lib 0.lib TT // c\n".into()));
        files.push(("second.inc".into(), "* models\n.lib 0.lib TT // c\n".into()));
        files.push(("third.inc".into(), ".include first.inc\n".into()));
        files.push(("bare.inc".into(), ".lib 0.lib // c\n".into()));
        files.push(("bare2.inc".into(), "* models\n.lib 0.lib // c\n".into()));
        files.push(("whole.lib".into(), "r2 out 0 3k\n".into()));
        let base = folder("comments", &files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect::<Vec<_>>());
        let at = |name: &str| base.join(name).display().to_string().replace('\\', "/");
        let mut cases: Vec<(&str, String)> = (0..headers.len()).flat_map(|file| [format!("{file}.lib"), format!("first{file}.lib")]).map(|file| ("unset ngbehavior", format!(".lib {} TT", at(&file)))).collect();
        cases.extend(["first.inc", "second.inc", "third.inc", "bare.inc", "bare2.inc"].map(|file| ("unset ngbehavior", format!(".include {}", at(file)))));
        cases.push(("unset ngbehavior", format!(".lib {} // c", at("0.lib"))));
        cases.push(("unset ngbehavior", format!(".lib {} outer", at("nested.lib"))));
        for comment in ["", " // c", " ; c", ";c", " $ c", " $c"] {
            cases.push(("unset ngbehavior", format!(".lib {} TT{comment}", at("0.lib"))));
            for (mode, word) in [("unset ngbehavior", ".include"), ("set ngbehavior=psa", ".lib")] {
                cases.push((mode, format!("{word} {}{comment}", at("whole.lib"))));
                cases.push((mode, format!("{word} \"{}\"{comment}", at("whole.lib"))));
            }
        }
        let reads_as_36 = [format!(".lib {} TT", at("9.lib")), format!(".include {}", at("first.inc")), format!(".include {}", at("second.inc")), format!(".include {}", at("third.inc"))];
        cases.retain(|(_, line)| !(cfg!(target_os = "linux") && reads_as_36.contains(line)));
        let ngspice = Ngspice::locate().unwrap();
        assert_eq!(LibLines::of(&["set ngbehavior=lta".to_string()]), LibLines::IncludeFiles);
        let mut differ = Vec::new();
        let mut read = 0;
        for (mode, line) in cases {
            let before = vec![mode.to_string()];
            let deck = format!("title\nv1 in 0 dc 4\nr1 in out 1k\nr3 out 0 1meg\n{line}\n.op\n.end");
            let volts = |netlist: String| ngspice.run(&Session { before: before.clone(), netlist, ..Session::default() }).ok().and_then(|found| found.get_real_vector("v(out)", Some(1)).first().map(|volts| (volts * 1e6).round()));
            let own = volts(deck.clone());
            let ours = inline(&deck, Some(&base), LibLines::of(&before)).ok().and_then(volts);
            read += u32::from(own.is_some_and(|volts| volts < 3.1e6));
            if own != ours {
                differ.push(format!("{mode}: {line}: ngspice {own:?}, inlined {ours:?}"));
            }
        }
        assert!(differ.is_empty(), "{differ:#?}");
        assert!(read > 28, "ngspice read the resistor of the file in {read} cases");
    }
}
