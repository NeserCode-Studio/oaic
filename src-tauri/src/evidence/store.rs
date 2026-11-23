use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::{manifest::EvidenceManifest, schema::EvidenceCase};
use crate::diagnostics::logging::current_timestamp;

#[derive(Debug, Clone)]
pub struct EvidenceStore {
    root: PathBuf,
}

impl EvidenceStore {
    pub fn new(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(root.join("cases"))?;
        fs::create_dir_all(root.join("summaries"))?;
        let store = Self { root };
        store.rebuild_manifest()?;
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root.join("manifest.json")
    }

    pub fn capability_matrix_path(&self) -> PathBuf {
        self.root
            .parent()
            .and_then(Path::parent)
            .map(|root| root.join("research").join("provider-capability-matrix.md"))
            .unwrap_or_else(|| PathBuf::from("provider-capability-matrix.md"))
    }

    pub fn save(&self, case: EvidenceCase) -> io::Result<()> {
        case.validate().map_err(io::Error::other)?;
        let path = self.case_path(&case.case_id)?;
        let content = serde_json::to_vec_pretty(&case).map_err(io::Error::other)?;
        fs::write(path, content)?;
        self.rebuild_manifest()
    }

    pub fn load_all(&self) -> io::Result<Vec<EvidenceCase>> {
        let mut cases = Vec::new();
        for entry in fs::read_dir(self.root.join("cases"))? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let content = fs::read_to_string(path)?;
            let case: EvidenceCase = serde_json::from_str(&content).map_err(io::Error::other)?;
            case.validate().map_err(io::Error::other)?;
            cases.push(case);
        }
        cases.sort_by(|left, right| left.case_id.cmp(&right.case_id));
        Ok(cases)
    }

    pub fn load_case(&self, case_id: &str) -> io::Result<EvidenceCase> {
        let path = self.case_path(case_id)?;
        let content = fs::read_to_string(path)?;
        let case: EvidenceCase = serde_json::from_str(&content).map_err(io::Error::other)?;
        case.validate().map_err(io::Error::other)?;
        Ok(case)
    }

    pub fn rebuild_manifest(&self) -> io::Result<()> {
        let cases = self.load_all()?;
        let manifest = EvidenceManifest::from_cases(&cases);
        let content = serde_json::to_vec_pretty(&manifest).map_err(io::Error::other)?;
        fs::write(self.manifest_path(), content)
    }

    pub fn read_manifest(&self) -> io::Result<EvidenceManifest> {
        let content = fs::read_to_string(self.manifest_path())?;
        serde_json::from_str(&content).map_err(io::Error::other)
    }

    pub fn read_capability_matrix(&self) -> io::Result<String> {
        fs::read_to_string(self.capability_matrix_path())
    }

    fn case_path(&self, case_id: &str) -> io::Result<PathBuf> {
        if !super::schema::is_safe_component(case_id) {
            return Err(io::Error::other("unsafe case id"));
        }
        let path = self.root.join("cases").join(format!("{}.json", case_id));
        let root = self.root.canonicalize()?;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("case path has no parent"))?
            .canonicalize()?;
        if !parent.starts_with(&root) {
            return Err(io::Error::other("case path escaped evidence root"));
        }
        Ok(path)
    }

    pub fn generated_at() -> String {
        current_timestamp()
    }
}
