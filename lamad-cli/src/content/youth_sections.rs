//! Youth content folders preserve the existing Study model and slide sequence.
use std::path::{Path, PathBuf};
use anyhow::{bail, Context, Result};
use crate::{job::Audience, model::study::Study, paths};

pub fn folder(number: u32) -> Result<PathBuf> {
    Ok(paths::studies_dir(Audience::Youth)?.join(number.to_string()))
}

/// Each file is one existing JSON field, making corrections local and reversible.
/// Older single-file JSON studies remain supported by the builder.
pub fn write(study: &Study) -> Result<PathBuf> {
    let number: u32 = study.numero_string().parse().context("folder studies need a numeric number")?;
    let dest = folder(number)?;
    std::fs::create_dir_all(&dest)?;
    let value = serde_json::to_value(study)?;
    for (key, value) in value.as_object().context("study must be an object")? {
        let path = dest.join(format!("{key}.json"));
        // Existing edits belong to the user. Export only fields not yet supplied.
        if !path.exists() {
            std::fs::write(path, serde_json::to_string_pretty(value)?)?;
        }
    }
    Ok(dest)
}

pub fn load(path: &Path) -> Result<Study> {
    if !path.is_dir() {
        return Ok(serde_json::from_slice(&std::fs::read(path)?)?);
    }
    let mut fields = serde_json::Map::new();
    for entry in std::fs::read_dir(path)? {
        let path = entry?.path();
        if path.extension().and_then(|v| v.to_str()) != Some("json") { continue; }
        let key = path.file_stem().and_then(|v| v.to_str()).context("invalid field filename")?;
        fields.insert(key.to_owned(), serde_json::from_slice(&std::fs::read(&path)?)
            .with_context(|| format!("read {}", path.display()))?);
    }
    Ok(serde_json::from_value(fields.into())?)
}

pub fn validate(study: &Study) -> Result<()> {
    if study.titulo.trim().is_empty() || study.idea_principal.trim().is_empty()
        || study.para_memorizar.texto.trim().is_empty() {
        bail!("youth title, idea principal and memorization text are required");
    }
    if study.propositos.len() != 3 || study.propositos.iter().any(|s| s.trim().is_empty()) {
        bail!("youth requires three nonempty purposes");
    }
    if study.lectura.cita.trim().is_empty() || study.lectura_packs().is_empty() {
        bail!("youth lectura requires a citation and verses");
    }
    for (name, packs) in [("comentario", study.comentario_packs()),
        ("introduccion", study.intro_packs()), ("conclusion", study.conclusion_packs())] {
        if packs.is_empty() || packs.iter().any(|s| s.trim().is_empty()) {
            bail!("youth {name} is incomplete");
        }
    }
    if study.puntos.len() != 3 { bail!("youth requires three development points"); }
    for (index, point) in study.puntos.iter().enumerate() {
        if point.n != index as u32 + 1 || point.titulo.trim().is_empty()
            || point.rango.trim().is_empty() || point.punto_texto_packs().is_empty() {
            bail!("youth point {} has missing title, citation or verses", index + 1);
        }
        for block in [&point.a, &point.b] {
            if block.titulo.trim().is_empty() || block.ab_packs().is_empty()
                || block.ab_packs().iter().any(|s| s.trim().is_empty()) {
                bail!("youth point {} has incomplete A/B content", point.n);
            }
        }
    }
    if study.section_images.len() != 3 { bail!("youth requires three section images"); }
    let root = paths::project_root()?;
    let images: Vec<_> = study.section_images.iter().map(|p| {
        let path = PathBuf::from(p);
        if path.is_absolute() { path } else { root.join(path) }
    }).collect();
    crate::build::assert_unique_image_files(&images, "youth section images")?;
    for path in images {
        if PathBuf::from(format!("{}.placeholder", path.display())).exists() {
            bail!("replace placeholder image {}", path.display());
        }
        let image = image::open(&path).with_context(|| format!("decode {}", path.display()))?;
        if image.width() < 1000 || image.height() < 500 {
            bail!("section image too small: {}", path.display());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_loader_rejects_missing_required_content() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("numero.json"), "10").unwrap();
        assert!(load(temp.path()).is_err());
    }

    #[test]
    fn malformed_field_reports_its_filename() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("lectura.json"), "{").unwrap();
        let error = load(temp.path()).unwrap_err();
        assert!(format!("{error:#}").contains("lectura.json"));
    }
}
