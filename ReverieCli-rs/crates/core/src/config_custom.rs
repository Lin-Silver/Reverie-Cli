use crate::custom_providers::storage;

impl ConfigStore {
    #[cfg(test)]
    pub(crate) fn custom_add(&self, snapshot: &storage::Snapshot, payload: &Value) -> io::Result<storage::Written> {
        storage::guard_write_scope(&self.path)?;
        let mut result=None;self.update_if(|_|{result=Some(storage::add(self,snapshot,payload)?);Ok(false)})?;Ok(result.unwrap())
    }
    #[cfg(test)]
    pub(crate) fn custom_delete(&self, snapshot: &storage::Snapshot, provider: &str) -> io::Result<storage::Written> {
        storage::guard_write_scope(&self.path)?;
        let mut result=None;self.update_if(|_|{result=Some(storage::delete(self,snapshot,provider)?);Ok(false)})?;Ok(result.unwrap())
    }
    pub(crate) fn custom_update_cancellable(&self, snapshot: &storage::Snapshot, provider: &str, edit: impl FnOnce(&mut Value)->io::Result<()>, cancelled: &impl Fn()->bool) -> io::Result<storage::Written> {
        storage::guard_write_scope(&self.path)?;
        let mut result=None;self.update_if_cancellable(cancelled, |_|{result=Some(storage::update_cancellable(self,snapshot,provider,edit,cancelled)?);Ok(false)})?;Ok(result.unwrap())
    }

    pub(crate) fn custom_save_cancellable(&self, snapshot: &storage::Snapshot, records: &[Value], cancelled: &impl Fn() -> bool) -> io::Result<storage::Written> {
        storage::guard_write_scope(&self.path)?;
        let mut result = None;
        self.update_if_cancellable(cancelled, |_| {
            result = Some(storage::save_records(self, snapshot, records, None, cancelled)?);
            Ok(false)
        })?;
        Ok(result.unwrap())
    }

    pub(crate) fn custom_backup_original_path(path: &Path) -> io::Result<PathBuf> {
        let directory=path.parent().ok_or_else(||io::Error::other("Missing backup parent"))?.join("backups");
        storage::guard_directory(&directory)?;
        let before:std::collections::HashSet<_>=if directory.is_dir() {
            fs::read_dir(&directory)?.map(|entry|entry.map(|entry|entry.path())).collect::<io::Result<_>>()?
        }else{std::collections::HashSet::new()};
        // A fresh store takes this operation's exact current bytes, rather than an old process-wide backup.
        Self::at(path.to_path_buf()).backup_original()?;
        let created:Vec<_>=fs::read_dir(directory)?.map(|entry|entry.map(|entry|entry.path())).collect::<io::Result<Vec<_>>>()?
            .into_iter().filter(|path|!before.contains(path)).collect();
        match created.as_slice() { [path]=>Ok(path.clone()), _=>Err(io::Error::other("Could not identify the original-byte backup")) }
    }

    pub(crate) fn custom_snapshot(&self, legacy: &Path) -> io::Result<storage::Snapshot> {
        storage::snapshot(&self.path, legacy)
    }

    pub(crate) fn custom_update(&self, snapshot: &storage::Snapshot, provider: &str, edit: impl FnOnce(&mut Value) -> io::Result<()>) -> io::Result<storage::Written> {
        self.custom_update_cancellable(snapshot,provider,edit,&||false)
    }

    pub(crate) fn custom_select(
        &self,
        snapshot: &storage::Snapshot,
        provider: &str,
        model: &str,
        context: Option<u64>,
        reasoning: Option<&str>,
    ) -> io::Result<storage::Written> {
        storage::guard_write_scope(&self.path)?;
        let mut result = None;
        self.update_if(|_| {
            result = Some(storage::select(self, snapshot, provider, model, context, reasoning)?);
            Ok(false)
        })?;
        Ok(result.unwrap())
    }

    pub(crate) fn custom_retry(&self, legacy: &Path, manifest: &Path) -> io::Result<storage::Written> {
        storage::guard_write_scope(&self.path)?;
        let mut result = None;
        self.update_if(|_| { result=Some(storage::retry(self,legacy,manifest)?); Ok(false) })?;
        Ok(result.unwrap())
    }

    pub(crate) fn custom_restore(&self, legacy: &Path, manifest: &Path) -> io::Result<()> {
        storage::guard_write_scope(&self.path)?;
        self.update_if(|_| { storage::restore(self,legacy,manifest)?; Ok(false) })?;
        Ok(())
    }
}
