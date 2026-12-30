//! Where rows go: into memory for the screen and the AI, or into a CSV file.

use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Cell, Column, Sink};
use crate::error::{Error, Result};
use crate::text;

/// How much one run may bring back, and how long it may take.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Rows to keep of each statement.
    pub rows: usize,
    /// Bytes to keep of the whole run.
    pub bytes: usize,
    /// `None` leaves it to the person watching and the server's own rules.
    pub time: Option<Duration>,
}

impl Limits {
    pub const PERSON: Self = Self {
        rows: 1_000,
        bytes: 64 * 1024 * 1024,
        time: None,
    };
    pub const AI: Self = Self {
        rows: 200,
        bytes: 4 * 1024 * 1024,
        time: Some(Duration::from_secs(30)),
    };
}

/// What one statement returned.
#[derive(Debug, Clone, Default)]
pub struct ResultSet {
    /// Empty when the statement returns no rows at all.
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Cell>>,
    /// The statement had more rows than were read.
    pub truncated: bool,
    /// Rows an `INSERT`, `UPDATE` or `DELETE` changed.
    pub affected: Option<u64>,
    pub duration: Duration,
}

pub(super) struct Collector {
    limits: Limits,
    bytes: usize,
    results: Vec<ResultSet>,
    current: ResultSet,
    started: Instant,
}

impl Collector {
    pub(super) fn new(limits: Limits) -> Self {
        Self {
            limits,
            bytes: 0,
            results: Vec::new(),
            current: ResultSet::default(),
            started: Instant::now(),
        }
    }

    pub(super) fn into_results(self) -> Vec<ResultSet> {
        self.results
    }
}

impl Sink for Collector {
    fn columns(&mut self, columns: Vec<Column>) -> Result<()> {
        self.current.columns = columns;
        Ok(())
    }

    fn row(&mut self, row: Vec<Cell>) -> Result<bool> {
        if self.current.rows.len() >= self.limits.rows || self.bytes >= self.limits.bytes {
            self.current.truncated = true;
            return Ok(false);
        }
        self.bytes += row.iter().map(Cell::size).sum::<usize>();
        self.current.rows.push(row);
        Ok(true)
    }

    fn done(&mut self, affected: Option<u64>) -> Result<()> {
        let mut result = std::mem::take(&mut self.current);
        result.affected = affected.filter(|_| result.columns.is_empty());
        result.duration = self.started.elapsed();
        self.started = Instant::now();
        self.results.push(result);
        Ok(())
    }
}

/// Writes beside the chosen file and moves into place at the end, so a stopped
/// export never looks like a finished one.
pub(super) struct CsvFile {
    target: PathBuf,
    partial: PathBuf,
    writer: Option<csv::Writer<BufWriter<File>>>,
    rows: u64,
}

impl CsvFile {
    pub(super) fn create(target: &Path) -> Result<Self> {
        let mut name = target.file_name().unwrap_or_default().to_os_string();
        name.push(".part");
        let partial = target.with_file_name(name);
        let mut file = BufWriter::new(File::create(&partial)?);
        // Without this mark, Excel does not read the file as UTF-8.
        file.write_all("\u{feff}".as_bytes())?;
        Ok(Self {
            target: target.to_owned(),
            partial,
            writer: Some(csv::Writer::from_writer(file)),
            rows: 0,
        })
    }

    fn write(&mut self, record: impl IntoIterator<Item = impl AsRef<[u8]>>) -> Result<()> {
        let writer = self.writer.as_mut().expect("open until it is finished");
        writer
            .write_record(record)
            .map_err(|error| write_error(&error))
    }

    pub(super) fn finish(mut self) -> Result<u64> {
        let writer = self.writer.take().expect("open until it is finished");
        writer
            .into_inner()
            .map_err(|error| write_error(error.error()))?
            .into_inner()
            .map_err(|error| write_error(error.error()))?
            .sync_all()?;
        std::fs::rename(&self.partial, &self.target)?;
        Ok(self.rows)
    }
}

fn write_error(error: &dyn std::fmt::Display) -> Error {
    Error::local(text!(
        "파일에 쓰지 못했습니다: {error}",
        "The file could not be written: {error}"
    ))
}

impl Sink for CsvFile {
    fn columns(&mut self, columns: Vec<Column>) -> Result<()> {
        self.write(columns.iter().map(|column| &column.name))
    }

    fn row(&mut self, row: Vec<Cell>) -> Result<bool> {
        let texts = row.iter().map(|cell| cell.text().unwrap_or_default());
        self.write(texts.map(std::borrow::Cow::into_owned))?;
        self.rows += 1;
        Ok(true)
    }

    fn done(&mut self, _affected: Option<u64>) -> Result<()> {
        Ok(())
    }
}

impl Drop for CsvFile {
    fn drop(&mut self) {
        // Still here after `finish` only when something went wrong on the way.
        if self.writer.take().is_some() || self.partial.exists() {
            let _ = std::fs::remove_file(&self.partial);
        }
    }
}
