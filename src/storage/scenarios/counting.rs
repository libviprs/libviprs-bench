use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use libviprs::planner::TileCoord;
use libviprs::pmtiles::{FileRangeReader, RangeReader, Reader};

use super::{ReaderFactory, TileReader};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub offset: u64,
    pub len: usize,
}

impl Request {
    pub fn end(&self) -> u64 {
        self.offset + self.len as u64
    }
}

#[derive(Debug)]
struct Inner {
    file: FileRangeReader,
    requests: Mutex<Vec<Request>>,
}

#[derive(Debug, Clone)]
pub struct CountingSource {
    inner: Arc<Inner>,
}

impl CountingSource {
    pub fn try_open(path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self {
            inner: Arc::new(Inner {
                file: FileRangeReader::open(path)
                    .map_err(|error| io::Error::other(error.to_string()))?,
                requests: Mutex::new(Vec::new()),
            }),
        })
    }

    pub fn requests(&self) -> Vec<Request> {
        self.locked().clone()
    }

    pub fn count(&self) -> u64 {
        self.locked().len() as u64
    }

    pub fn bytes(&self) -> u64 {
        self.locked().iter().map(|r| r.len as u64).sum()
    }

    pub fn forget(&self) {
        self.locked().clear();
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, Vec<Request>> {
        self.inner
            .requests
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl RangeReader for CountingSource {
    fn read_range(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        self.locked().push(Request { offset, len });
        self.inner.file.read_range(offset, len)
    }

    fn size(&self) -> io::Result<Option<u64>> {
        self.inner.file.size()
    }
}

pub struct CountingReader {
    reader: Reader<CountingSource>,
    source: CountingSource,
    open: Vec<Request>,
    tile_data: (u64, u64),
    root_entries: u64,
}

impl CountingReader {
    pub fn open_requests(&self) -> &[Request] {
        &self.open
    }

    pub fn root_entries(&self) -> u64 {
        self.root_entries
    }

    pub fn tile_data_range(&self) -> (u64, u64) {
        self.tile_data
    }

    pub fn in_tile_section(&self, requests: &[Request]) -> Vec<Request> {
        let (start, len) = self.tile_data;
        let end = start + len;
        requests
            .iter()
            .copied()
            .filter(|r| r.offset < end && r.end() > start)
            .collect()
    }

    pub fn counted<T>(&self, body: impl FnOnce(&Self) -> T) -> (T, Vec<Request>) {
        self.source.forget();
        let out = body(self);
        (out, self.source.requests())
    }
}

impl TileReader for CountingReader {
    fn tile(&self, coord: TileCoord) -> Result<Option<Vec<u8>>, String> {
        let z =
            u8::try_from(coord.level).map_err(|_| "a level PMTiles cannot address".to_string())?;
        self.reader
            .get_tile(z, coord.col, coord.row)
            .map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone)]
pub struct CountingFactory {
    archive: PathBuf,
}

impl CountingFactory {
    pub fn new(archive: impl Into<PathBuf>) -> Self {
        Self {
            archive: archive.into(),
        }
    }

    pub fn fresh_counting(&self) -> Result<Arc<CountingReader>, String> {
        let source = CountingSource::try_open(&self.archive).map_err(|e| e.to_string())?;
        let reader = Reader::new(source.clone()).map_err(|e| e.to_string())?;
        let header = reader.header();
        let tile_data = (header.tile_data_offset, header.tile_data_length);
        let root_entries = reader.root_entries().len() as u64;
        let open = source.requests();
        source.forget();
        Ok(Arc::new(CountingReader {
            reader,
            source,
            open,
            tile_data,
            root_entries,
        }))
    }
}

impl ReaderFactory for CountingFactory {
    fn fresh(&self) -> Result<Arc<dyn TileReader>, String> {
        Ok(self.fresh_counting()?)
    }
}
