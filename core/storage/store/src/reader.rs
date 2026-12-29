use crate::catalog::ChunkRef;
use crate::client::Client;
use crate::Error;
use commonty_storage_core::index::Version;
use std::io::{self, Read, Seek, SeekFrom};

// A file opened for reading at any position: a seek costs nothing, and a read
// fetches only the chunk under the cursor (from the device's cache, or the
// blocks of the one or two data pieces holding it).
pub struct FileReader<'a> {
    client: &'a Client,
    refs: Vec<ChunkRef>,
    // starts[i] is where chunk i begins in the file
    starts: Vec<u64>,
    size: u64,
    pos: u64,
    current: Option<(usize, Vec<u8>)>,
}

impl<'a> FileReader<'a> {
    pub fn new(client: &'a Client, v: &Version) -> Result<FileReader<'a>, Error> {
        Ok(FileReader::of(client, client.manifest(v)?.to_vec()))
    }

    // chunks one after the other, a file's or not
    pub(crate) fn of(client: &'a Client, refs: Vec<ChunkRef>) -> FileReader<'a> {
        let mut starts = Vec::with_capacity(refs.len());
        let mut at = 0;
        for r in &refs {
            starts.push(at);
            at += r.len;
        }
        FileReader {
            client,
            refs,
            starts,
            size: at,
            pos: 0,
            current: None,
        }
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    fn chunk_at(&self, pos: u64) -> usize {
        self.starts.partition_point(|&s| s <= pos).saturating_sub(1)
    }
}

impl Read for FileReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let i = self.chunk_at(self.pos);
        if self.current.as_ref().map(|c| c.0) != Some(i) {
            let data = self
                .client
                .read_chunk(&self.refs[i])
                .map_err(|e| io::Error::other(e.to_string()))?;
            self.current = Some((i, data));
        }
        let data = match &self.current {
            Some((_, d)) => d,
            None => return Ok(0),
        };
        let within = (self.pos - self.starts[i]) as usize;
        let n = (data.len() - within).min(buf.len());
        buf[..n].copy_from_slice(&data[within..within + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for FileReader<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::End(d) => self.size as i128 + d as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start",
            ));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}
