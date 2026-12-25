// Port of KiCad 10.0.8 libs/kimath/include/geometry/shape_file_io.h and src/geometry/shape_file_io.cpp.

use std::fs::{File, OpenOptions};
use std::io::Write;

use super::shape::ShapeRef;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoMode {
    Read,
    Append,
    Write,
}

enum Sink {
    Stdout,
    File(File),
    Closed,
}

pub struct ShapeFileIo {
    sink: Sink,
    group_active: bool,
    mode: IoMode,
}

impl ShapeFileIo {
    pub fn to_stdout() -> ShapeFileIo {
        ShapeFileIo { sink: Sink::Stdout, group_active: false, mode: IoMode::Write }
    }

    pub fn open(filename: &str, mode: IoMode) -> ShapeFileIo {
        let sink = if filename.is_empty() {
            Sink::Closed
        } else {
            let opened = match mode {
                IoMode::Read => File::open(filename),
                IoMode::Write => File::create(filename),
                IoMode::Append => OpenOptions::new().append(true).create(true).open(filename),
            };
            opened.map_or(Sink::Closed, Sink::File)
        };
        ShapeFileIo { sink, group_active: false, mode }
    }

    pub fn begin_group(&mut self, name: &str) {
        assert!(self.mode != IoMode::Read, "a reader cannot write");
        if matches!(self.sink, Sink::Closed) {
            return;
        }
        self.print(&format!("group {name}\n"));
        self.group_active = true;
    }

    pub fn end_group(&mut self) {
        assert!(self.mode != IoMode::Read, "a reader cannot write");
        if matches!(self.sink, Sink::Closed) || !self.group_active {
            return;
        }
        self.print("endgroup\n");
        self.group_active = false;
    }

    pub fn write(&mut self, shape: ShapeRef<'_>, name: &str) {
        assert!(self.mode != IoMode::Read, "a reader cannot write");
        if matches!(self.sink, Sink::Closed) {
            return;
        }
        if !self.group_active {
            self.print("group default\n");
        }
        let formatted = shape.format(true);
        self.print(&format!("shape {} {} {}\n", shape.shape_type() as i32, name, formatted));
        self.flush();
    }

    fn print(&mut self, text: &str) {
        let _ = match &mut self.sink {
            Sink::Stdout => std::io::stdout().write_all(text.as_bytes()),
            Sink::File(file) => file.write_all(text.as_bytes()),
            Sink::Closed => Ok(()),
        };
    }

    fn flush(&mut self) {
        let _ = match &mut self.sink {
            Sink::Stdout => std::io::stdout().flush(),
            Sink::File(file) => file.flush(),
            Sink::Closed => Ok(()),
        };
    }
}

impl Drop for ShapeFileIo {
    fn drop(&mut self) {
        if matches!(self.sink, Sink::Closed) {
            return;
        }
        if self.group_active && self.mode != IoMode::Read {
            self.print("endgroup\n");
        }
    }
}
