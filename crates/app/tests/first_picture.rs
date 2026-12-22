use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn pictures(cache: &Path) -> Vec<PathBuf> {
    let Ok(groups) = std::fs::read_dir(cache.join("kpic")) else { return Vec::new() };
    groups.flatten().flat_map(|group| std::fs::read_dir(group.path()).into_iter().flatten().flatten().map(|entry| entry.path())).filter(|path| path.extension().is_some_and(|extension| extension == "kpic")).collect()
}

fn stored(cache: &Path, log: &str) -> ([u32; 2], Vec<u8>) {
    let pictures = pictures(cache);
    assert_eq!(pictures.len(), 1, "one picture is kept: {pictures:?}\n{log}");
    let bytes = std::fs::read(&pictures[0]).expect("the picture is read");
    let side = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"));
    ([side(64), side(68)], bytes)
}

fn open(root: &Path, project: &Path, frames: &str, size: &str) -> (String, Vec<PathBuf>) {
    let out = root.join(frames);
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).expect("the frame folder is made");
    let own = root.join("own");
    std::fs::create_dir_all(&own).expect("the settings folder is made");
    let mut command = Command::new(env!("CARGO_BIN_EXE_kelvin-app"));
    command.arg(project.file_name().expect("a file name")).current_dir(project.parent().expect("a folder")).args(["--size", size, "--scale", "1", "--realtime", "--fps", "30", "--frames", "150", "--every", "5", "--out"]).arg(&out);
    for name in ["APPDATA", "LOCALAPPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "KICAD_CONFIG_HOME", "KICAD_CACHE_HOME", "TMP", "TEMP", "TMPDIR"] {
        command.env(name, &own);
    }
    command.env("KELVIN_CACHE_DIR", root.join("cache")).env("KELVIN_OFFLINE", "1").env("KELVIN_OPEN_TRACE", "1").stdin(Stdio::null());
    let output = command.output().expect("the app starts");
    let log = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "the app ended with {}:\n{log}", output.status);
    let mut written: Vec<PathBuf> = std::fs::read_dir(&out).expect("the frames are listed").flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|extension| extension == "png")).collect();
    written.sort_by_key(|path| (path.as_os_str().len(), path.clone()));
    (log, written)
}

const BAR_H: u32 = 52;
const SIDEBAR_W: u32 = 244;

fn board_canvas(window: [u32; 2]) -> [u32; 4] {
    [SIDEBAR_W, BAR_H, window[0] - SIDEBAR_W, window[1] - BAR_H]
}

fn middle_of_the_canvas(frame: &Path) -> Vec<u8> {
    let image = image::open(frame).expect("a frame decodes").into_rgba8();
    let [x, y, width, height] = board_canvas([image.width(), image.height()]);
    let (centre_x, centre_y) = (x + width / 2, y + height / 2);
    (centre_y - 100..centre_y + 100).flat_map(|y| (centre_x - 200..centre_x + 200).map(move |x| (x, y))).flat_map(|(x, y)| image.get_pixel(x, y).0).collect()
}

#[test]
#[ignore = "release: first picture integration copies pic_programmer demo opens frames size 1196x848 stored not rewritten no jump"]
fn an_open_keeps_the_boards_picture_and_the_next_open_of_the_same_board_shows_it_without_a_jump() {
    let reference = PathBuf::from(std::env::var_os("KELVIN_REF").expect("KELVIN_REF names the KiCad reference directory"));
    let root = std::env::temp_dir().join(format!("kelvin-first-picture-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let copy = root.join("project");
    std::fs::create_dir_all(&copy).expect("the project folder is made");
    for entry in std::fs::read_dir(reference.join("kicad/demos/pic_programmer")).expect("the demo is read").flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), copy.join(entry.file_name())).expect("a demo file is copied");
    }
    let project = copy.join("pic_programmer.kicad_pro");
    let cache = root.join("cache");

    let (log, _) = open(&root, &project, "first", "1440x900");
    assert!(!log.contains("first picture: shown"), "{log}");
    let (size, kept) = stored(&cache, &log);
    let [_, _, width, height] = board_canvas([1440, 900]);
    assert_eq!(size, [width, height], "the picture is the board canvas beside the sidebar and under the bar, from a bare file name:\n{log}");

    let (log, frames) = open(&root, &project, "second", "1440x900");
    assert!(log.contains("first picture: shown"), "{log}");
    assert_eq!(stored(&cache, &log).1, kept, "a picture that fits is not written again");
    let settled = middle_of_the_canvas(frames.last().expect("frames were written"));
    let shown: Vec<bool> = frames.iter().map(|frame| middle_of_the_canvas(frame) == settled).collect();
    let from = shown.iter().position(|same| *same).expect("the last frame equals itself");
    assert!(from + 1 < shown.len(), "only the final frame showed a settled board: {shown:?}");
    assert!(shown[from..].iter().all(|same| *same), "the board under the picture never changes once shown: {shown:?}");

    let (log, _) = open(&root, &project, "smaller", "1100x700");
    let [_, _, width, height] = board_canvas([1100, 700]);
    assert_eq!(stored(&cache, &log).0, [width, height], "a window of another size replaces the picture");

    let board = copy.join("pic_programmer.kicad_pcb");
    let mut bytes = std::fs::read(&board).expect("the board is read");
    bytes.push(b'\n');
    std::fs::write(&board, bytes).expect("the board is changed");
    let (log, _) = open(&root, &project, "changed", "1100x700");
    assert!(!log.contains("first picture: shown"), "a changed board shows no stored picture:\n{log}");
    assert_eq!(pictures(&cache).len(), 2, "the changed board keeps its own picture:\n{log}");
    let _ = std::fs::remove_dir_all(&root);
}
