// Port of KiCad 10.0.8 3d-viewer/3d_cache/3d_cache.cpp (S3D_CACHE::load, S3D_CACHE::GetModel, checkCache, getHash,
// loadCacheData and saveCacheData) and 3d-viewer/3d_canvas/board_adapter.cpp (BOARD_ADAPTER::GetFootprintLibraryPath).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rayon::prelude::*;

use crate::geom::mmh3_hash::{Hash128, Mmh3Hash};
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::shared::Shared;
use crate::project::embedded_sheet::embedded_sheet_path;
use crate::project::env_vars::Environment;
use crate::project::pcm::user_cache_base;
use crate::project::Project;

use super::discovery::{installed_model_dirs, library_relative, locate};
use super::PluginManager;
use super::resolver::FilenameResolver;
use super::s3d_model::{S3dModel, SMaterial, SMesh};
use super::stock;

const CACHE_MAGIC: &[u8] = b"KELVIN-3DC\n";
const CACHE_FORMAT_VERSION: u32 = 2;
const SOURCE_HASH: &str = env!("KELVIN_ENGINE_SOURCE_HASH");

struct CacheEntry {
    mod_time: Option<SystemTime>,
    model: Option<S3dModel>,
}

pub struct ModelCache {
    resolver: FilenameResolver,
    plugins: PluginManager,
    footprint_libraries: Vec<(String, PathBuf)>,
    entries: HashMap<PathBuf, CacheEntry>,
    cache_dir: Option<PathBuf>,
    installed_dirs: Vec<PathBuf>,
    stock_names: BTreeMap<String, String>,
    stock_absent: BTreeSet<String>,
    embedded: HashMap<String, PathBuf>,
}

pub fn embedded_models(board: &Board) -> HashMap<String, PathBuf> {
    let mut found = HashMap::new();
    for footprint in &board.footprints {
        for model in &footprint.models {
            let path = embedded_sheet_path(&model.filename, |name| {
                footprint.embedded_files.get(name).or_else(|| board.embedded_files.get(name)).map(|file| (file.data_hash.clone(), file.compressed_encoded_data.clone()))
            });
            if let Some((_, path)) = path {
                found.insert(model.filename.clone(), path);
            }
        }
    }
    found
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn model_cache_dir() -> Option<PathBuf> {
    Some(user_cache_base()?.join("kelvin").join("10.0").join("3d"))
}

impl ModelCache {
    pub fn new(project: Option<&Project>, board_dir: &Path) -> ModelCache {
        let environment = project.map_or_else(Environment::from_process, |project| project.environment.clone());
        let footprint_libraries = project
            .map(|project| project.footprint_libraries().into_iter().map(|library| (library.nickname, library.path)).collect())
            .unwrap_or_default();
        ModelCache {
            resolver: FilenameResolver::new(environment, Some(board_dir)),
            plugins: PluginManager::default(),
            footprint_libraries,
            entries: HashMap::new(),
            cache_dir: model_cache_dir(),
            installed_dirs: Vec::new(),
            stock_names: BTreeMap::new(),
            stock_absent: BTreeSet::new(),
            embedded: HashMap::new(),
        }
    }

    pub fn load_embedded(&mut self, board: &Board) {
        self.embedded = embedded_models(board);
    }

    pub fn with_text_vars(mut self, project: Option<&Project>, overrides: &BTreeMap<String, String>) -> ModelCache {
        self.resolver = self.resolver.with_text_vars(project.map(|project| &project.file), overrides);
        self
    }

    pub fn substituting_missing_wrl(mut self) -> ModelCache {
        self.resolver.substitute_missing_wrl = true;
        self
    }

    pub fn with_installed_libraries(mut self) -> ModelCache {
        self.installed_dirs = installed_model_dirs(self.resolver.environment());
        match stock::cache_dir() {
            Some(dir) => self.with_stock_models(&dir),
            None => self,
        }
    }

    pub fn with_stock_models(mut self, dir: &Path) -> ModelCache {
        if dir.is_dir() && !self.installed_dirs.iter().any(|known| known == dir) {
            self.installed_dirs.push(dir.to_path_buf());
        }
        let manifest = stock::read_manifest(dir);
        self.stock_names = manifest.names;
        self.stock_absent = manifest.absent;
        self
    }

    pub fn absent_from_stock_library(&self, relative: &str) -> bool {
        self.stock_absent.contains(relative)
    }

    pub fn installed_dirs(&self) -> &[PathBuf] {
        &self.installed_dirs
    }

    pub fn resolves_as_configured(&self, file_name: &str, base_path: &str) -> bool {
        self.resolver.resolve_for_load(file_name, base_path).is_some()
    }

    pub fn resolve_loadable(&self, file_name: &str, base_path: &str) -> Option<PathBuf> {
        self.embedded.get(file_name).cloned().or_else(|| locate_in(&self.resolver, &self.installed_dirs, &self.stock_names, file_name, base_path))
    }

    pub fn footprint_library_path(&self, footprint: &Footprint) -> String {
        self.footprint_libraries
            .iter()
            .find(|(nickname, _)| *nickname == footprint.fpid.library)
            .map(|(_, path)| path.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn resolve(&self, file_name: &str, base_path: &str) -> Option<PathBuf> {
        self.embedded.get(file_name).cloned().or_else(|| self.resolver.resolve_path(file_name, base_path))
    }

    pub fn not_found(&self, file_name: &str, base_path: &str) -> Option<String> {
        let tried = self.resolver.expanded(file_name);
        (!tried.starts_with("kicad-embed://") && self.resolve_loadable(file_name, base_path).is_none()).then(|| tried.replace('\\', "/"))
    }

    pub fn get_model(&mut self, file_name: &str, base_path: &str) -> Option<&S3dModel> {
        let full = self.resolve_loadable(file_name, base_path)?;
        let mod_time = modified(&full);
        self.resolved_model(&full, mod_time)
    }

    pub fn resolved_model(&mut self, full: &Path, mod_time: Option<SystemTime>) -> Option<&S3dModel> {
        if self.is_stale(full, mod_time) {
            let model = load(&mut self.plugins, full, self.cache_dir.as_deref());
            self.entries.insert(full.to_path_buf(), CacheEntry { mod_time, model });
        }
        self.entries[full].model.as_ref()
    }

    pub fn loaded_model(&self, full: &Path) -> Option<&S3dModel> {
        self.entries.get(full)?.model.as_ref()
    }

    fn is_stale(&self, full: &Path, mod_time: Option<SystemTime>) -> bool {
        self.entries.get(full).is_none_or(|entry| entry.mod_time != mod_time)
    }

    pub fn preload_footprints(&mut self, footprints: &[Shared<Footprint>]) {
        let base_paths: Vec<String> = footprints.iter().map(|footprint| self.footprint_library_path(footprint)).collect();
        let requests: Vec<(&str, &str)> = footprints
            .iter()
            .zip(&base_paths)
            .flat_map(|(footprint, base_path)| footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()).map(move |model| (model.filename.as_str(), base_path.as_str())))
            .collect();
        self.preload(&requests);
    }

    pub fn preload(&mut self, requests: &[(&str, &str)]) {
        self.preload_resolved(requests);
    }

    pub fn preload_resolved(&mut self, requests: &[(&str, &str)]) -> Vec<Option<(PathBuf, Option<SystemTime>)>> {
        let (resolver, installed_dirs, stock_names, embedded) = (&self.resolver, &self.installed_dirs, &self.stock_names, &self.embedded);
        let resolved: Vec<Option<(PathBuf, Option<SystemTime>)>> = requests
            .par_iter()
            .map(|(file_name, base_path)| embedded.get(*file_name).cloned().or_else(|| locate_in(resolver, installed_dirs, stock_names, file_name, base_path)).map(|full| {
                let mod_time = modified(&full);
                (full, mod_time)
            }))
            .collect();
        let mut pending: Vec<(PathBuf, Option<SystemTime>)> = Vec::new();
        for (full, mod_time) in resolved.iter().flatten() {
            if loads_alone(full) && self.is_stale(full, *mod_time) && !pending.iter().any(|(path, _)| path == full) {
                pending.push((full.clone(), *mod_time));
            }
        }
        let cache_dir = self.cache_dir.as_deref();
        let loaded: Vec<Option<S3dModel>> = pending.par_iter().map(|(full, _)| load(&mut PluginManager::default(), full, cache_dir)).collect();
        for ((full, mod_time), model) in pending.into_iter().zip(loaded) {
            self.entries.insert(full, CacheEntry { mod_time, model });
        }
        resolved
    }
}

fn locate_in(resolver: &FilenameResolver, installed_dirs: &[PathBuf], stock_names: &BTreeMap<String, String>, file_name: &str, base_path: &str) -> Option<PathBuf> {
    resolver
        .resolve_for_load(file_name, base_path)
        .or_else(|| locate(installed_dirs, file_name))
        .or_else(|| library_relative(file_name).is_none().then(|| stock_names.get(stock::file_name(file_name))).flatten().and_then(|relative| locate(installed_dirs, relative)))
}

fn load(plugins: &mut PluginManager, full: &Path, cache_dir: Option<&Path>) -> Option<S3dModel> {
    let Some((cache_dir, hash)) = cache_dir.filter(|_| loads_alone(full)).zip(get_hash(full)) else {
        return load_source(plugins, full);
    };
    let header = cache_header(full, &hash);
    let cache_name = cache_dir.join(cache_base_name(full, &hash) + ".3dc");
    if let Some(model) = load_cache_data(&cache_name, &header) {
        return Some(model);
    }
    let model = load_source(plugins, full)?;
    save_cache_data(cache_dir, &cache_name, &header, &model);
    Some(model)
}

fn load_source(plugins: &mut PluginManager, full: &Path) -> Option<S3dModel> {
    plugins.load_3d_model(full).and_then(|mut scene| {
        scene.swap_parents_as_cached();
        scene.get_model()
    })
}

fn loads_alone(full: &Path) -> bool {
    let ext = full.extension().map(|ext| ext.to_string_lossy().to_lowercase()).unwrap_or_default();
    !matches!(ext.as_str(), "idf" | "emn")
}

fn get_hash(full: &Path) -> Option<Hash128> {
    let mut file = File::open(full).ok()?;
    let mut hash = Mmh3Hash::new(0xA1B2_C3D4);
    let mut block = vec![0u8; 4096];
    loop {
        let read = file.read(&mut block).ok()?;
        if read == 0 {
            break;
        }
        hash.add_data(&block);
    }
    Some(hash.digest())
}

fn path_bytes(full: &Path) -> Vec<u8> {
    full.to_string_lossy().into_owned().into_bytes()
}

fn cache_base_name(full: &Path, hash: &Hash128) -> String {
    let mut path_hash = Mmh3Hash::new(0xA1B2_C3D4);
    path_hash.add_data(&path_bytes(full));
    format!("{}-{}", hash.to_string_hex(), path_hash.digest().to_string_hex())
}

fn cache_header(full: &Path, hash: &Hash128) -> Vec<u8> {
    let mut header = CACHE_MAGIC.to_vec();
    header.extend_from_slice(&CACHE_FORMAT_VERSION.to_le_bytes());
    for text in [SOURCE_HASH.as_bytes(), &path_bytes(full)] {
        header.extend_from_slice(&(text.len() as u64).to_le_bytes());
        header.extend_from_slice(text);
    }
    header.extend_from_slice(&hash.value64[0].to_le_bytes());
    header.extend_from_slice(&hash.value64[1].to_le_bytes());
    header
}

fn load_cache_data(cache_name: &Path, header: &[u8]) -> Option<S3dModel> {
    let bytes = fs::read(cache_name).ok()?;
    let mut reader = CacheReader { rest: bytes.strip_prefix(header)? };
    let model = reader.model()?;
    reader.rest.is_empty().then_some(model)
}

fn save_cache_data(cache_dir: &Path, cache_name: &Path, header: &[u8], model: &S3dModel) {
    if fs::create_dir_all(cache_dir).is_err() || cache_name.exists() && !cache_name.is_file() {
        return;
    }
    let mut bytes = header.to_vec();
    write_model(&mut bytes, model);
    let partial = cache_name.with_extension(format!("3dc.{}.part", std::process::id()));
    if fs::write(&partial, &bytes).is_err() || fs::rename(&partial, cache_name).is_err() {
        let _ = fs::remove_file(&partial);
    }
}

fn write_floats<const N: usize>(bytes: &mut Vec<u8>, values: &[[f32; N]]) {
    bytes.extend_from_slice(&(values.len() as u64).to_le_bytes());
    for value in values.iter().flatten() {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
}

fn write_model(bytes: &mut Vec<u8>, model: &S3dModel) {
    bytes.extend_from_slice(&(model.materials.len() as u64).to_le_bytes());
    for material in &model.materials {
        for value in [material.ambient, material.diffuse, material.emissive, material.specular].iter().flatten().chain([&material.shininess, &material.transparency]) {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&(model.meshes.len() as u64).to_le_bytes());
    for mesh in &model.meshes {
        write_floats(bytes, &mesh.positions);
        write_floats(bytes, &mesh.normals);
        bytes.push(u8::from(mesh.colors.is_some()));
        write_floats(bytes, mesh.colors.as_deref().unwrap_or_default());
        bytes.extend_from_slice(&(mesh.face_idx.len() as u64).to_le_bytes());
        for index in &mesh.face_idx {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        bytes.extend_from_slice(&mesh.material_idx.to_le_bytes());
    }
}

struct CacheReader<'a> {
    rest: &'a [u8],
}

impl CacheReader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.rest.split_first_chunk::<N>()?;
        self.rest = rest;
        Some(*head)
    }

    fn count(&mut self, item_bytes: usize) -> Option<usize> {
        let count = usize::try_from(u64::from_le_bytes(self.take()?)).ok()?;
        (count.checked_mul(item_bytes)? <= self.rest.len()).then_some(count)
    }

    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take()?))
    }

    fn floats<const N: usize>(&mut self) -> Option<Vec<[f32; N]>> {
        let count = self.count(4 * N)?;
        (0..count).map(|_| (0..N).map(|_| self.f32()).collect::<Option<Vec<f32>>>()?.try_into().ok()).collect()
    }

    fn colour(&mut self) -> Option<[f32; 3]> {
        Some([self.f32()?, self.f32()?, self.f32()?])
    }

    fn model(&mut self) -> Option<S3dModel> {
        let materials = (0..self.count(1)?)
            .map(|_| {
                Some(SMaterial {
                    ambient: self.colour()?,
                    diffuse: self.colour()?,
                    emissive: self.colour()?,
                    specular: self.colour()?,
                    shininess: self.f32()?,
                    transparency: self.f32()?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let meshes = (0..self.count(1)?)
            .map(|_| {
                let positions = self.floats()?;
                let normals = self.floats()?;
                let has_colors = self.take::<1>()?[0];
                let colors = self.floats()?;
                let colors = match has_colors {
                    0 if colors.is_empty() => None,
                    1 => Some(colors),
                    _ => return None,
                };
                let face_idx = (0..self.count(4)?).map(|_| self.u32()).collect::<Option<Vec<u32>>>()?;
                Some(SMesh { positions, normals, colors, face_idx, material_idx: self.u32()? })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(S3dModel { materials, meshes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::common::embedded_files::compress_and_encode;
    use crate::pcb::embedded::{EmbeddedFile, EmbeddedFileType};
    use crate::jobs::ExportPcb3d;
    use crate::pcb::export::vrml::board_vrml_text;
    use crate::pcb::export::Reporter;

    const CUBE: &str = include_str!("step/cube.step");

    #[test]
    fn a_cached_model_equals_the_loaded_model() {
        let dir = crate::test_ref::scratch("same");
        let model_file = dir.join("cube.step");
        fs::write(&model_file, CUBE).expect("the model is written");
        let cache_dir = dir.join("3d");
        let cold = load(&mut PluginManager::default(), &model_file, Some(&cache_dir)).expect("the cube loads");
        assert_eq!(fs::read_dir(&cache_dir).expect("the cache folder exists").count(), 1);
        let warm = load(&mut PluginManager::default(), &model_file, Some(&cache_dir)).expect("the cache entry loads");
        assert_eq!(cold, warm);
        assert_eq!(Some(cold), load_source(&mut PluginManager::default(), &model_file));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_changed_file_is_read_again_and_an_embedded_model_loads_until_it_is_removed() {
        {
            let dir = crate::test_ref::scratch("changed");
            let model_file = dir.join("model.step");
            let cache_dir = dir.join("3d");
            fs::write(&model_file, CUBE).expect("the model is written");
            let first = load(&mut PluginManager::default(), &model_file, Some(&cache_dir)).expect("the cube loads");
            let scaled = CUBE.replace("10.", "20.");
            assert_ne!(scaled, CUBE);
            fs::write(&model_file, &scaled).expect("the model is changed");
            let second = load(&mut PluginManager::default(), &model_file, Some(&cache_dir)).expect("the changed cube loads");
            assert_ne!(first, second);
            assert_eq!(Some(second), load_source(&mut PluginManager::default(), &model_file));
            assert_eq!(fs::read_dir(&cache_dir).expect("the cache folder exists").count(), 2);
            let _ = fs::remove_dir_all(&dir);
        }
        {
            let name = "embedded-cube.step";
            let (compressed_encoded_data, data_hash) = compress_and_encode(CUBE.as_bytes());
            let mut footprint = crate::pcb::parse_footprint(&format!("(footprint \"A\" (layer \"F.Cu\") (model \"kicad-embed://{name}\"))")).expect("the footprint parses");
            footprint.embedded_files.insert(name.into(), EmbeddedFile { name: name.into(), file_type: EmbeddedFileType::Model, compressed_encoded_data, data_hash });
            let mut board = Board::default();
            board.footprints.push(footprint.into());
            let mut cache = ModelCache::new(None, Path::new(""));
            let link = format!("kicad-embed://{name}");
            cache.load_embedded(&board);
            assert!(cache.get_model(&link, "").is_some_and(|model| !model.meshes.is_empty()));
            let shapes = |board: &Board| {
                let job = ExportPcb3d { vrml_model_dir: String::new(), ..ExportPcb3d::default() };
                let text = board_vrml_text(board, Path::new("embedded.kicad_pcb"), None, &job, Path::new("embedded.wrl"), false, &mut Reporter::default()).expect("an export").expect("a scene");
                text.matches("Shape {").count()
            };
            let mut bare = board.clone();
            bare.footprints.clear();
            assert!(shapes(&board) > shapes(&bare), "the VRML export holds the embedded model");
            let mut removed = board.clone();
            removed.footprints = vec![{
                let mut footprint = Footprint::clone(&board.footprints[0]);
                footprint.embedded_files.clear();
                footprint.into()
            }];
            cache.load_embedded(&removed);
            assert!(cache.get_model(&link, "").is_none(), "a removed attachment stops resolving");
        }
    }

    #[test]
    fn a_damaged_cache_entry_is_replaced() {
        let dir = crate::test_ref::scratch("damaged");
        let model_file = dir.join("cube.step");
        let cache_dir = dir.join("3d");
        fs::write(&model_file, CUBE).expect("the model is written");
        let cold = load(&mut PluginManager::default(), &model_file, Some(&cache_dir)).expect("the cube loads");
        let entry = fs::read_dir(&cache_dir).expect("the cache folder exists").next().expect("one entry").expect("an entry").path();
        let bytes = fs::read(&entry).expect("the entry reads");
        fs::write(&entry, &bytes[..bytes.len() - 3]).expect("the entry is cut");
        assert_eq!(load(&mut PluginManager::default(), &model_file, Some(&cache_dir)), Some(cold.clone()));
        assert_eq!(fs::read(&entry).expect("the entry reads again"), bytes);
        let _ = fs::remove_dir_all(&dir);
    }
}
