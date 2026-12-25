use std::path::PathBuf;

use kelvin_engine::vcs::diff::{diff_boards, diff_schematics, json_report, markdown_report, resolve_pair, text_report, Diff, DiffError, DocKind, Pair};
use kelvin_render::diff::{board_strip, schematic_strip, StripOptions};

use crate::cli::Outcome;

const OPTIONS: &str = "
Compares two versions item by item: what was added, removed, moved (with offset and rotation) or changed
(with the changed properties), and which pins joined or left each net.

  FILE                    HEAD against the saved file
  REV FILE                a commit, branch or tag against the saved file
  REV1 REV2 FILE          two revisions (also REV1..REV2 FILE)
  OLD NEW                 two files (also REV:PATH for either)

FILE may be the project (.kicad_pro) or its directory.

  -o, --output OUT.png    also draw the whole document and one before/after crop of each changed area
  --format FORMAT         text (default), markdown (for a pull request comment) or json
  --theme THEME           light (default) or dark picture
  --crops N               the largest number of cropped areas in the picture (default 8)
  --limit N               the largest number of changes in the summary (default 60)
  --exit-code             exit with code 1 when the versions differ";

#[derive(Debug, PartialEq)]
enum Format {
    Text,
    Markdown,
    Json,
}

#[derive(Debug)]
struct Request {
    sources: Vec<String>,
    output: Option<PathBuf>,
    format: Format,
    strip: StripOptions,
    limit: usize,
    exit_code: bool,
}

fn usage(kind: DocKind) -> String {
    let noun = if kind == DocKind::Board { "pcb" } else { "sch" };
    format!("usage: kelvin {noun} diff [OLD] [NEW] FILE.{} [options]\n{OPTIONS}", kind.extension())
}

fn parse(kind: DocKind, args: &[String]) -> Result<Option<Request>, String> {
    let mut request = Request { sources: Vec::new(), output: None, format: Format::Text, strip: StripOptions::default(), limit: 60, exit_code: false };
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().cloned().ok_or_else(|| format!("{word} needs a value\n{}", usage(kind)));
        let number = |text: String| text.parse::<usize>().map_err(|_| format!("{word} needs a whole number, not `{text}`"));
        match word.as_str() {
            "-h" | "--help" => return Ok(None),
            "-o" | "--output" => request.output = Some(PathBuf::from(value()?)),
            "--format" => {
                request.format = match value()?.as_str() {
                    "text" => Format::Text,
                    "markdown" | "md" => Format::Markdown,
                    "json" => Format::Json,
                    other => return Err(format!("--format is text, markdown or json, not `{other}`")),
                }
            }
            "--theme" => {
                request.strip.dark = match value()?.as_str() {
                    "light" => false,
                    "dark" => true,
                    other => return Err(format!("--theme is light or dark, not `{other}`")),
                }
            }
            "--crops" => request.strip.crops = number(value()?)?.min(40),
            "--limit" => request.limit = number(value()?)?,
            "--exit-code" => request.exit_code = true,
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}\n{}", usage(kind))),
            _ => request.sources.push(word.clone()),
        }
    }
    if request.sources.is_empty() {
        return Err(usage(kind));
    }
    Ok(Some(request))
}

pub type Picture = Option<Result<Vec<u8>, String>>;

pub fn compare(pair: &Pair, strip: impl FnOnce(&Diff) -> Option<StripOptions>) -> Result<(Diff, Picture), DiffError> {
    let title = pair.title();
    match pair.kind {
        DocKind::Board => {
            let (before, after) = (pair.before.board()?, pair.after.board()?);
            let diff = diff_boards(&before, &after);
            let picture = strip(&diff).map(|options| board_strip(&before, &after, &diff, &title, &options));
            Ok((diff, picture))
        }
        DocKind::Schematic => {
            let (before, after) = (pair.before.schematic()?, pair.after.schematic()?);
            let diff = diff_schematics(&before, &after)?;
            let picture = strip(&diff).map(|options| schematic_strip(&before, &after, &diff, &title, &options));
            Ok((diff, picture))
        }
    }
}

fn execute(kind: DocKind, request: &Request) -> Result<Outcome, String> {
    let here = std::env::current_dir().map_err(|error| format!("the current directory: {error}"))?;
    let pair = resolve_pair(kind, &request.sources, &here).map_err(|error| error.to_string())?;
    let (diff, picture) = compare(&pair, |_| request.output.is_some().then_some(request.strip)).map_err(|error| error.to_string())?;
    let picture = picture.transpose().map_err(|failure| format!("no GPU device for rendering: {failure}; run without -o for the summary"))?;
    let mut outcome = Outcome::default();
    if let (Some(path), Some(picture)) = (&request.output, picture) {
        std::fs::write(path, picture).map_err(|error| format!("{}: {error}", path.display()))?;
        outcome.stderr = format!("wrote {}\n", path.display());
    }
    outcome.stdout = match request.format {
        Format::Text => text_report(&diff, &pair.title(), request.limit),
        Format::Markdown => markdown_report(&diff, &pair.title(), request.limit),
        Format::Json => format!("{:#}\n", json_report(&diff, &pair.title(), request.limit)),
    };
    outcome.code = i32::from(request.exit_code && !diff.is_empty());
    Ok(outcome)
}

pub fn run(kind: DocKind, args: &[String]) -> Outcome {
    let failed = |message: String| Outcome::failed(2, message);
    match parse(kind, args) {
        Ok(None) => Outcome::said(format!("{}\n", usage(kind))),
        Ok(Some(request)) => execute(kind, &request).unwrap_or_else(failed),
        Err(message) => failed(message),
    }
}
