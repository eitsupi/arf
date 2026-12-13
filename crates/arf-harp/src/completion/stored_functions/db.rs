//! Cached access to installed code databases.

use super::FunctionKind;
use rd_rds::lazyload::{LazyLoadIndex, RecordLocation};
use rd_rds::package::InstalledCodeDb;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

/// An opened code database and the names stored at each record location.
pub(super) struct CodeDb {
    database: InstalledCodeDb,
    names_by_location: HashMap<(u64, u64), Vec<String>>,
    identity: Option<Identity>,
}

/// Length and modification time of the index and data files, to notice a
/// reinstalled package.
type Identity = [(u64, SystemTime); 2];

static CACHE: LazyLock<Mutex<HashMap<PathBuf, Arc<CodeDb>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

impl CodeDb {
    /// The data file (`R/<pkg>.rdb`) the database reads.
    pub(super) fn data_path(&self) -> &Path {
        self.database.data_path()
    }

    /// The type of the uniquely named stored binding `name`.
    pub(super) fn kind_by_name(&self, name: &str) -> FunctionKind {
        match self.database.inspect_stored_binding(name) {
            Ok(inspection) => FunctionKind::from_stored_kind(inspection.kind()),
            Err(_) => FunctionKind::Unknown,
        }
    }

    /// The type of the binding stored at `location`, if exactly one binding
    /// is stored there.
    pub(super) fn kind_at(&self, location: RecordLocation) -> FunctionKind {
        let key = (location.offset(), location.length());
        match self.names_by_location.get(&key).map(Vec::as_slice) {
            Some([name]) => self.kind_by_name(name),
            _ => FunctionKind::Unknown,
        }
    }
}

fn identity(database: &InstalledCodeDb) -> Option<Identity> {
    let file = |path: &Path| {
        let metadata = std::fs::metadata(path).ok()?;
        Some((metadata.len(), metadata.modified().ok()?))
    };
    Some([file(database.index_path())?, file(database.data_path())?])
}

/// Open the code database of the package installed at `package_dir`,
/// reusing a cached copy while its files are unchanged.
pub(super) fn open(package_dir: &Path) -> Option<Arc<CodeDb>> {
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(cached) = cache.get(package_dir)
        && cached.identity.is_some()
        && identity(&cached.database) == cached.identity
    {
        return Some(Arc::clone(cached));
    }

    let database = InstalledCodeDb::open(package_dir).ok()?;
    let index = LazyLoadIndex::open(database.index_path()).ok()?;
    let mut names_by_location: HashMap<(u64, u64), Vec<String>> = HashMap::new();
    for variable in index.variables() {
        if let Some(location) = variable.location() {
            names_by_location
                .entry((location.offset(), location.length()))
                .or_default()
                .push(variable.name().to_owned());
        }
    }
    let identity = identity(&database);
    let opened = Arc::new(CodeDb {
        database,
        names_by_location,
        identity,
    });
    cache.insert(package_dir.to_owned(), Arc::clone(&opened));
    Some(opened)
}
