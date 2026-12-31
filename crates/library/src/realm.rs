//! Minimal read-only reader for Realm database files, the format of osu!lazer's `client.realm`.
//!
//! Only what the library needs is implemented: walking a table's rows and reading integers,
//! booleans, floats, strings, timestamps, links and lists of links. The game may be writing to the
//! file while it is read, so every access is bounds-checked and nothing here trusts the contents.
//!
//! A file is a tree of arrays. Each array has an 8 byte header holding its element width and
//! count; elements are either plain integers or offsets of other arrays.

use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::path::Path;

#[derive(Debug)]
pub enum RealmError {
    Io(std::io::Error),
    NotARealm,
    /// The file uses a layout this reader does not know.
    UnsupportedVersion(u8),
    Corrupt,
    MissingTable(String),
    MissingColumn(String),
}

impl fmt::Display for RealmError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "could not open osu!'s database: {e}"),
            Self::NotARealm => write!(f, "client.realm is not a Realm database"),
            Self::UnsupportedVersion(v) => write!(f, "osu!'s database uses format {v}, which is not supported yet"),
            Self::Corrupt => write!(f, "osu!'s database could not be read"),
            Self::MissingTable(t) => write!(f, "osu!'s database has no table {t}"),
            Self::MissingColumn(c) => write!(f, "osu!'s database has no column {c}"),
        }
    }
}

impl std::error::Error for RealmError {}

impl From<std::io::Error> for RealmError {
    fn from(e: std::io::Error) -> Self {
        RealmError::Io(e)
    }
}

type Result<T> = std::result::Result<T, RealmError>;

/// Row identifier. Links store the key of the row they point to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key(pub i64);

pub struct Realm {
    data: memmap2::Mmap,
    tables: HashMap<String, usize>,
}

const FILE_HEADER: usize = 24;
const ARRAY_HEADER: usize = 8;
/// Levels of the row tree. Each one splits 256 ways, so real files need at most four or five.
const MAX_DEPTH: usize = 10;

impl Realm {
    pub fn open(path: &Path) -> Result<Realm> {
        let file = File::open(path)?;
        // SAFETY: the mapping is read-only and only ever read as plain bytes. If osu! rewrites part
        // of the file meanwhile, the parser sees inconsistent data and reports an error.
        let data = unsafe { memmap2::Mmap::map(&file)? };
        let header = data.get(..FILE_HEADER).ok_or(RealmError::NotARealm)?;
        if &header[16..20] != b"T-DB" {
            return Err(RealmError::NotARealm);
        }
        let slot = (header[23] & 1) as usize;
        let version = header[20 + slot];
        if !(20..=24).contains(&version) {
            return Err(RealmError::UnsupportedVersion(version));
        }
        let top = u64::from_le_bytes(header[slot * 8..slot * 8 + 8].try_into().unwrap()) as usize;

        let mut realm = Realm { data, tables: HashMap::new() };
        let top = realm.array(top)?;
        let names = realm.strings(top.reference(0)?)?;
        let tables = realm.array(top.reference(1)?)?;
        let tables =
            names.into_iter().enumerate().map(|(i, name)| Ok((name, tables.reference(i)?))).collect::<Result<_>>()?;
        realm.tables = tables;
        Ok(realm)
    }

    pub fn table(&self, name: &str) -> Result<Table<'_>> {
        let at = *self.tables.get(name).ok_or_else(|| RealmError::MissingTable(name.into()))?;
        let top = self.array(at)?;
        let spec = self.array(top.reference(0)?)?;
        let names = self.strings(spec.reference(1)?)?;
        let attributes = self.array(spec.reference(2)?)?;
        let keys = self.array(spec.reference(5)?)?;
        let columns = names
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let column = Column {
                    // The low 16 bits of a column key are its slot in every cluster.
                    slot: (keys.get(i)? & 0xffff) as usize + 1,
                    nullable: attributes.get(i)? & 16 != 0,
                };
                Ok((name, column))
            })
            .collect::<Result<_>>()?;
        Ok(Table { realm: self, root: top.reference(2)?, columns })
    }

    fn array(&self, at: usize) -> Result<Array<'_>> {
        let bytes =
            self.data.get(at..).filter(|_| at >= FILE_HEADER && at.is_multiple_of(8)).ok_or(RealmError::Corrupt)?;
        let header = bytes.get(..ARRAY_HEADER).ok_or(RealmError::Corrupt)?;
        let flags = header[4];
        let len = (header[5] as usize) << 16 | (header[6] as usize) << 8 | header[7] as usize;
        let width = [0, 1, 2, 4, 8, 16, 32, 64][(flags & 7) as usize];
        // The width either counts bits per element, bytes per element, or is ignored for raw bytes.
        let size = match flags >> 3 & 3 {
            0 => (len * width).div_ceil(8),
            1 => len * width,
            2 => len,
            _ => return Err(RealmError::Corrupt),
        };
        let data = bytes.get(ARRAY_HEADER..ARRAY_HEADER + size).ok_or(RealmError::Corrupt)?;
        Ok(Array {
            inner: flags & 0x80 != 0,
            has_refs: flags & 0x40 != 0,
            context: flags & 0x20 != 0,
            width,
            len,
            data,
        })
    }

    fn strings(&self, at: usize) -> Result<Vec<String>> {
        let array = self.array(at)?;
        (0..array.len).map(|i| Ok(self.string_in(&array, i, false)?.unwrap_or_default())).collect()
    }

    /// Strings are stored in one of three layouts, depending on the longest one in the array.
    fn string_in(&self, array: &Array, i: usize, nullable: bool) -> Result<Option<String>> {
        if i >= array.len && !array.has_refs {
            return Err(RealmError::Corrupt);
        }
        let bytes = if !array.has_refs {
            // Short: fixed size slots whose last byte tells how much of the slot is unused.
            if array.width == 0 {
                return Ok((!nullable).then(String::new));
            }
            let slot = &array.data[i * array.width..][..array.width];
            let unused = slot[array.width - 1] as usize;
            if unused == array.width {
                return Ok(None);
            }
            &slot[..(array.width - 1).checked_sub(unused).ok_or(RealmError::Corrupt)?]
        } else if !array.context {
            // Medium: one shared blob plus the end offset of each string.
            let ends = self.array(array.reference(0)?)?;
            let blob = self.array(array.reference(1)?)?;
            if nullable && array.len > 2 && self.array(array.reference(2)?)?.get(i)? != 0 {
                return Ok(None);
            }
            let start = if i == 0 { 0 } else { ends.get(i - 1)? as usize };
            let end = ends.get(i)? as usize;
            blob.data.get(start..end.saturating_sub(1).max(start)).ok_or(RealmError::Corrupt)?
        } else {
            // Long: every string has its own blob.
            let at = array.get(i)?;
            if at == 0 {
                return Ok(None);
            }
            let blob = self.array(at as usize)?;
            &blob.data[..blob.len.saturating_sub(1)]
        };
        Ok(Some(String::from_utf8_lossy(bytes).into_owned()))
    }
}

struct Array<'a> {
    inner: bool,
    has_refs: bool,
    context: bool,
    width: usize,
    len: usize,
    data: &'a [u8],
}

impl Array<'_> {
    fn get(&self, i: usize) -> Result<i64> {
        if i >= self.len {
            return Err(RealmError::Corrupt);
        }
        let bytes = |n: usize| &self.data[i * n..i * n + n];
        Ok(match self.width {
            0 => 0,
            w @ (1 | 2 | 4) => (self.data[i * w / 8] >> (i * w % 8) & ((1 << w) - 1)) as i64,
            8 => self.data[i] as i8 as i64,
            16 => i16::from_le_bytes(bytes(2).try_into().unwrap()) as i64,
            32 => i32::from_le_bytes(bytes(4).try_into().unwrap()) as i64,
            _ => i64::from_le_bytes(bytes(8).try_into().unwrap()),
        })
    }

    fn reference(&self, i: usize) -> Result<usize> {
        usize::try_from(self.get(i)?).map_err(|_| RealmError::Corrupt)
    }

    /// Nullable integers keep the value that stands for null in the first slot.
    fn get_nullable(&self, i: usize) -> Result<Option<i64>> {
        let (null, value) = (self.get(0)?, self.get(i + 1)?);
        Ok((value != null).then_some(value))
    }
}

#[derive(Clone, Copy)]
pub struct Column {
    slot: usize,
    nullable: bool,
}

pub struct Table<'a> {
    realm: &'a Realm,
    root: usize,
    columns: HashMap<String, Column>,
}

/// Position of a row: the cluster holding it and its index inside.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    cluster: usize,
    index: usize,
    pub key: Key,
}

impl<'a> Table<'a> {
    pub fn column(&self, name: &str) -> Result<Column> {
        self.columns.get(name).copied().ok_or_else(|| RealmError::MissingColumn(name.into()))
    }

    /// Every row, in key order.
    pub fn rows(&self) -> Result<Vec<Row>> {
        let mut rows = Vec::new();
        self.walk(self.root, 0, 0, &mut rows)?;
        Ok(rows)
    }

    fn walk(&self, at: usize, base: i64, depth: usize, rows: &mut Vec<Row>) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(RealmError::Corrupt);
        }
        let node = self.realm.array(at)?;
        if !node.inner {
            let count = self.cluster_len(&node)?;
            for index in 0..count {
                let key = Key(base + self.cluster_key(&node, index)?);
                rows.push(Row { cluster: at, index, key });
            }
            return Ok(());
        }
        for child in 0..node.len.saturating_sub(FIRST_CHILD) {
            self.walk(node.reference(FIRST_CHILD + child)?, base + self.child_key(&node, child)?, depth + 1, rows)?;
        }
        Ok(())
    }

    pub fn find(&self, key: Key) -> Result<Option<Row>> {
        let (mut at, mut rest) = (self.root, key.0);
        for _ in 0..MAX_DEPTH {
            let node = self.realm.array(at)?;
            if !node.inner {
                let count = self.cluster_len(&node)?;
                // Keys grow at least as fast as indices, so the row cannot be past its own key.
                for index in (0..count.min(usize::try_from(rest).unwrap_or(0) + 1)).rev() {
                    let found = self.cluster_key(&node, index)?;
                    if found == rest {
                        return Ok(Some(Row { cluster: at, index, key }));
                    }
                    if found < rest {
                        break;
                    }
                }
                return Ok(None);
            }
            let children = node.len.saturating_sub(FIRST_CHILD);
            let mut chosen = None;
            for child in 0..children {
                let start = self.child_key(&node, child)?;
                if start > rest {
                    break;
                }
                chosen = Some((child, start));
            }
            let Some((child, start)) = chosen else { return Ok(None) };
            at = node.reference(FIRST_CHILD + child)?;
            rest -= start;
        }
        Err(RealmError::Corrupt)
    }

    fn cluster_len(&self, node: &Array) -> Result<usize> {
        let keys = node.get(0)?;
        if keys & 1 != 0 { Ok((keys >> 1) as usize) } else { Ok(self.realm.array(keys as usize)?.len) }
    }

    fn cluster_key(&self, node: &Array, index: usize) -> Result<i64> {
        let keys = node.get(0)?;
        if keys & 1 != 0 { Ok(index as i64) } else { unsigned(&self.realm.array(keys as usize)?, index) }
    }

    fn child_key(&self, node: &Array, child: usize) -> Result<i64> {
        let keys = node.get(0)?;
        if keys != 0 {
            return unsigned(&self.realm.array(keys as usize)?, child);
        }
        let depth = node.get(1)? >> 1;
        Ok((child as i64) << (8 * depth.clamp(1, 7)))
    }

    fn leaf(&self, row: Row, column: Column) -> Result<Array<'a>> {
        self.realm.array(self.realm.array(row.cluster)?.reference(column.slot)?)
    }

    pub fn int(&self, row: Row, column: Column) -> Result<Option<i64>> {
        let leaf = self.leaf(row, column)?;
        if column.nullable { leaf.get_nullable(row.index) } else { leaf.get(row.index).map(Some) }
    }

    pub fn bool(&self, row: Row, column: Column) -> Result<bool> {
        Ok(self.leaf(row, column)?.get(row.index)? & 1 != 0)
    }

    pub fn double(&self, row: Row, column: Column) -> Result<f64> {
        let leaf = self.leaf(row, column)?;
        let bytes = leaf.data.get(row.index * 8..row.index * 8 + 8).ok_or(RealmError::Corrupt)?;
        Ok(f64::from_le_bytes(bytes.try_into().unwrap()))
    }

    pub fn string(&self, row: Row, column: Column) -> Result<Option<String>> {
        let leaf = self.leaf(row, column)?;
        self.realm.string_in(&leaf, row.index, column.nullable)
    }

    /// Seconds since the Unix epoch.
    pub fn timestamp(&self, row: Row, column: Column) -> Result<Option<i64>> {
        let seconds = self.leaf(row, column)?.reference(0)?;
        self.realm.array(seconds)?.get_nullable(row.index)
    }

    pub fn link(&self, row: Row, column: Column) -> Result<Option<Key>> {
        let key = self.leaf(row, column)?.get(row.index)?;
        Ok((key != 0).then(|| Key(key - 1)))
    }

    pub fn links(&self, row: Row, column: Column) -> Result<Vec<Key>> {
        let at = self.leaf(row, column)?.reference(row.index)?;
        let mut keys = Vec::new();
        if at != 0 {
            self.list(at, 0, &mut keys)?;
        }
        Ok(keys)
    }

    fn list(&self, at: usize, depth: usize, keys: &mut Vec<Key>) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(RealmError::Corrupt);
        }
        let node = self.realm.array(at)?;
        if node.inner {
            // Inner nodes start with the child size and end with the total size.
            for i in 1..node.len.saturating_sub(1) {
                self.list(node.reference(i)?, depth + 1, keys)?;
            }
            return Ok(());
        }
        for i in 0..node.len {
            keys.push(Key(node.get(i)?));
        }
        Ok(())
    }
}

/// Slots before the children in an inner node: keys, depth and row count.
const FIRST_CHILD: usize = 3;

/// Cluster keys are stored without a sign.
fn unsigned(array: &Array, i: usize) -> Result<i64> {
    let value = array.get(i)?;
    Ok(match array.width {
        8 => value as u8 as i64,
        16 => value as u16 as i64,
        32 => value as u32 as i64,
        _ => value,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_files_are_rejected() {
        let path = std::env::temp_dir().join(format!("rewind-not-a-realm-{}", std::process::id()));
        std::fs::write(&path, [0u8; 64]).unwrap();
        assert!(matches!(Realm::open(&path), Err(RealmError::NotARealm)));
        std::fs::remove_file(path).unwrap();
    }
}
