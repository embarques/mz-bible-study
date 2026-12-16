//! Numbered youth sections use the youth Study model and its own slide sequence.
use crate::{
    job::Audience,
    model::study::{AbBlock, Lectura, Numero, ParaMemorizar, Proximo, Punto, StringOrList, Study},
    paths,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
struct Manifest {
    numero: Numero,
    titulo: String,
    base_biblica: Vec<String>,
    omit_proximo: bool,
    #[serde(default)]
    template: Option<String>,
    #[serde(default = "youth")]
    audience: String,
}
fn youth() -> String {
    "youth".into()
}

pub fn folder(number: u32) -> Result<PathBuf> {
    Ok(paths::studies_dir(Audience::Youth)?.join(number.to_string()))
}

fn put(root: &Path, section: &str, file: &str, value: &str) -> Result<()> {
    let dir = root.join(section);
    fs::create_dir_all(&dir)?;
    let file = dir.join(file);
    if !file.exists() {
        fs::write(file, format!("{}\n", value.trim()))?;
    }
    Ok(())
}

fn body(raw: &Option<String>, slides: &Option<Vec<String>>) -> String {
    slides
        .as_ref()
        .map(|v| v.join("\n\n"))
        .unwrap_or_else(|| raw.clone().unwrap_or_default())
}

fn passage(cite: &str, verses: &[String]) -> String {
    format!("CITA: {cite}\n\n{}", verses.join("\n"))
}

/// Export missing files only. Existing section edits are authoritative.
pub fn write(study: &Study) -> Result<PathBuf> {
    let dest = folder(study.numero_string().parse()?)?;
    write_at(study, &dest)?;
    Ok(dest)
}

/// Explicit re-preparation replaces the tree while retaining the prior edits.
pub fn replace(study: &Study) -> Result<PathBuf> {
    let dest = folder(study.numero_string().parse()?)?;
    let parent = dest.parent().context("section folder needs a parent")?;
    fs::create_dir_all(parent)?;
    let staging = tempfile::tempdir_in(parent)?;
    let fresh = staging.path().join("sections");
    write_at(study, &fresh)?;
    if dest.exists() {
        let archive = tempfile::Builder::new().prefix("previous-youth-sections-").tempdir_in(parent)?;
        let archive = archive.keep();
        fs::rename(&dest, archive.join("sections"))?;
    }
    fs::rename(&fresh, &dest)?;
    Ok(dest)
}

fn write_at(study: &Study, dest: &Path) -> Result<()> {
    let manifest = Manifest {
        numero: study.numero.clone(),
        titulo: study.titulo.clone(),
        base_biblica: study.base_biblica_lines(),
        omit_proximo: study.proximo.is_none(),
        template: study.template.clone(),
        audience: youth(),
    };
    put(
        dest,
        "",
        "manifest.toml",
        &toml::to_string_pretty(&manifest)?,
    )?;
    put(dest, "01-title", "title.txt", &study.titulo)?;
    put(
        dest,
        "01-title",
        "base_biblica.txt",
        &study.base_biblica_lines().join("\n"),
    )?;
    for (index, block) in reading_blocks(study)?.iter().enumerate() {
        put(dest, "02-lectura", &format!("block-{:02}.txt", index + 1),
            &passage(&block.cita, &block.versiculos))?;
    }
    put(
        dest,
        "03-propositos",
        "content.txt",
        &study.propositos.join("\n"),
    )?;
    put(
        dest,
        "04-idea-principal",
        "content.txt",
        &study.idea_principal,
    )?;
    put(
        dest,
        "05-para-memorizar",
        "texto.txt",
        &study.para_memorizar.texto,
    )?;
    put(
        dest,
        "05-para-memorizar",
        "cita.txt",
        study.para_memorizar.cita.as_deref().unwrap_or(""),
    )?;
    put(
        dest,
        "06-comentario",
        "body.txt",
        &body(&study.comentario, &study.comentario_slides),
    )?;
    put(
        dest,
        "07-introduccion",
        "body.txt",
        &body(&study.introduccion, &study.introduccion_slides),
    )?;
    let mut index = 8;
    for (i, point) in study.puntos.iter().enumerate() {
        let name = format!("{index:02}-tema-{}", i + 1);
        put(
            dest,
            &name,
            "header.txt",
            &format!("TITULO: {}\nRANGO: {}", point.titulo, point.rango),
        )?;
        let verses = point
            .texto_slides
            .as_ref()
            .map(|v| v.concat())
            .unwrap_or_else(|| point.texto_biblico.clone());
        put(
            dest,
            &name,
            "texto-biblico.txt",
            &passage(&point.rango, &verses),
        )?;
        for (letter, block) in [("A", &point.a), ("B", &point.b)] {
            index += 1;
            let name = format!("{index:02}-tema-{}-{letter}", i + 1);
            put(dest, &name, "title.txt", &block.titulo)?;
            put(dest, &name, "body.txt", &body(&block.cuerpo, &block.slides))?;
        }
        index += 1;
    }
    put(
        dest,
        &format!("{index:02}-conclusion"),
        "body.txt",
        &body(&study.conclusion, &study.conclusion_slides),
    )?;
    if let Some(next) = &study.proximo {
        let name = format!("{:02}-proximo", index + 1);
        put(dest, &name, "numero.txt", &next.numero.to_string())?;
        put(dest, &name, "title.txt", &next.titulo)?;
        put(
            dest,
            &name,
            "base_biblica.txt",
            &next
                .base_biblica
                .as_ref()
                .map(|v| v.as_lines())
                .unwrap_or_default()
                .join("\n"),
        )?;
    }
    // Preserve legacy/custom image locations using a portable list.
    put(
        dest,
        "images",
        "paths.txt",
        &study.section_images.join("\n"),
    )?;
    Ok(())
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path)
        .with_context(|| format!("read {}", path.display()))
        .map(|s| s.trim().to_owned())
}

fn section(root: &Path, kind: &str) -> Result<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root)? {
        let p = entry?.path();
        if p.is_dir()
            && p.file_name()
                .and_then(|v| v.to_str())
                .and_then(|v| v.split_once('-'))
                .is_some_and(|(_, k)| k == kind)
        {
            found.push(p);
        }
    }
    if found.len() != 1 {
        bail!("expected one {kind} folder under {}", root.display());
    }
    Ok(found.remove(0))
}

fn load_passage(path: &Path) -> Result<Lectura> {
    let text = read(path)?;
    let mut lines = text.lines();
    let cite = lines
        .next()
        .and_then(|v| v.strip_prefix("CITA:"))
        .context("passage needs CITA:")?
        .trim()
        .to_owned();
    let versiculos = lines
        .filter(|v| !v.trim().is_empty())
        .map(str::to_owned)
        .collect();
    Ok(Lectura {
        cita: cite,
        versiculos,
    })
}

pub fn load(path: &Path) -> Result<Study> {
    if !path.is_dir() {
        return Ok(serde_json::from_slice(&fs::read(path)?)?);
    }
    let manifest: Manifest = toml::from_str(&read(&path.join("manifest.toml"))?)?;
    if manifest.audience != "youth" {
        bail!("youth folder has audience {}", manifest.audience);
    }
    let front =
        |kind: &str, file: &str| -> Result<String> { read(&section(path, kind)?.join(file)) };
    let mut puntos = Vec::new();
    for n in 1..=3 {
        let dir = section(path, &format!("tema-{n}"))?;
        let header = read(&dir.join("header.txt"))?;
        let field = |key: &str| -> Result<String> {
            Ok(header
                .lines()
                .find_map(|v| v.strip_prefix(key))
                .context("missing tema header field")?
                .trim()
                .to_owned())
        };
        let a = |letter: &str| -> Result<AbBlock> {
            let dir = section(path, &format!("tema-{n}-{letter}"))?;
            Ok(AbBlock {
                titulo: read(&dir.join("title.txt"))?,
                cuerpo: Some(read(&dir.join("body.txt"))?),
                slides: None,
            })
        };
        let verses = load_passage(&dir.join("texto-biblico.txt"))?;
        let rango = field("RANGO:")?;
        if rango != verses.cita {
            bail!("tema {n} citation disagrees with Texto Bíblico");
        }
        puntos.push(Punto {
            n,
            titulo: field("TITULO:")?,
            rango,
            texto_biblico: verses.versiculos,
            texto_slides: None,
            a: a("A")?,
            b: a("B")?,
        });
    }
    let proximo = if manifest.omit_proximo {
        None
    } else {
        let dir = section(path, "proximo")?;
        Some(Proximo {
            numero: Numero::Text(read(&dir.join("numero.txt"))?),
            titulo: read(&dir.join("title.txt"))?,
            base_biblica: Some(StringOrList::Many(
                read(&dir.join("base_biblica.txt"))?
                    .lines()
                    .map(str::to_owned)
                    .collect(),
            )),
        })
    };
    let image_list = path.join("images/paths.txt");
    let section_images = if image_list.is_file() {
        read(&image_list)?.lines().map(str::to_owned).collect()
    } else {
        (1..=3)
            .map(|i| {
                path.join(format!("images/section{i}.png"))
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    };
    let lectura_dir = section(path, "lectura")?;
    let mut block_paths = fs::read_dir(&lectura_dir)?.map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    block_paths.retain(|p| p.file_name().and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("block-") && n.ends_with(".txt")));
    block_paths.sort();
    let lectura_bloques = block_paths.iter().map(|p| load_passage(p)).collect::<Result<Vec<_>>>()?;
    let lectura = Lectura {
        cita: lectura_bloques.iter().map(|b| b.cita.as_str()).collect::<Vec<_>>().join("; "),
        versiculos: lectura_bloques.iter().flat_map(|b| b.versiculos.clone()).collect(),
    };
    Ok(Study {
        numero: manifest.numero,
        titulo: front("title", "title.txt")?,
        base_biblica: Some(StringOrList::Many(
            front("title", "base_biblica.txt")?
                .lines()
                .map(str::to_owned)
                .collect(),
        )),
        lectura,
        lectura_bloques,
        lectura_slides: None,
        propositos: front("propositos", "content.txt")?
            .lines()
            .map(str::to_owned)
            .collect(),
        idea_principal: front("idea-principal", "content.txt")?,
        para_memorizar: ParaMemorizar {
            texto: front("para-memorizar", "texto.txt")?,
            cita: Some(front("para-memorizar", "cita.txt")?),
        },
        comentario: Some(front("comentario", "body.txt")?),
        comentario_slides: None,
        introduccion: Some(front("introduccion", "body.txt")?),
        introduccion_slides: None,
        conclusion: Some(front("conclusion", "body.txt")?),
        conclusion_slides: None,
        puntos,
        proximo,
        section_images,
        audience: Some(youth()),
        template: manifest.template,
    })
}

/// Keep each printed passage independent, including legacy combined JSON input.
pub(crate) fn reading_blocks(study: &Study) -> Result<Vec<Lectura>> {
    let blocks = if !study.lectura_bloques.is_empty() {
        study.lectura_bloques.clone()
    } else {
        let verses = study.lectura_slides.as_ref().map(|v| v.concat())
            .unwrap_or_else(|| study.lectura.versiculos.clone());
        scripture_blocks(&study.lectura.cita, &verses)?
    };
    for block in &blocks {
        if block.cita.trim().is_empty() || block.versiculos.is_empty()
            || block.versiculos.iter().any(|v| v.trim().is_empty()) {
            bail!("each youth reading passage requires its own citation and whole verses");
        }
    }
    if blocks.is_empty() { bail!("youth reading passages are missing"); }
    Ok(blocks)
}

/// Shared passage boundaries for both Lectura and every Texto Bíblico point.
pub(crate) fn scripture_blocks(citation: &str, verses: &[String]) -> Result<Vec<Lectura>> {
    let blocks = {
        let citations = citation.split(';').map(str::trim)
            .filter(|v| !v.is_empty()).collect::<Vec<_>>();
        if citations.len() <= 1 {
            vec![Lectura { cita: citation.to_owned(), versiculos: verses.to_vec() }]
        } else {
            let mut result = Vec::new();
            let mut remaining = verses;
            for (index, citation) in citations.iter().enumerate() {
                let end = if index + 1 == citations.len() { remaining.len() } else {
                    let next = citations[index + 1];
                    let reference = regex::Regex::new(r"(\d+):(\d+)")?;
                    let target = reference.captures(next).context("reading citation needs chapter:verse")?;
                    let verse_marker = regex::Regex::new(r"^(?:(?:[1-3]\s+)?[A-Za-zÁÉÍÓÚÜÑáéíóúüñ]+\s+)?(?:\d+:)?(\d+)\s")?;
                    // A bare number can also occur in the preceding chapter.
                    // Prefer the explicit boundary when the scan provides one.
                    let marker = format!("{}:{} ", &target[1], &target[2]);
                    let full = format!("{}:{} ", next.split_once(':').unwrap().0, &target[2]);
                    let candidates = remaining.iter().enumerate().skip(1);
                    candidates.clone().find(|(_, v)| v.starts_with(&marker) || v.starts_with(&full))
                        .or_else(|| candidates.into_iter().find(|(_, v)| {
                            verse_marker.captures(v).is_some_and(|c| c[1] == target[2])
                        }))
                        .map(|(i, _)| i)
                        .context("combined reading needs identifiable passage starts; use lectura_bloques")?
                };
                result.push(Lectura { cita: citation.to_string(), versiculos: remaining[..end].to_vec() });
                remaining = &remaining[end..];
            }
            result
        }
    };
    if blocks.iter().any(|b| b.cita.trim().is_empty() || b.versiculos.is_empty()) {
        bail!("each scripture passage needs a citation and verses");
    }
    Ok(blocks)
}

pub fn validate(study: &Study) -> Result<()> {
    reading_blocks(study)?;
    if study.titulo.trim().is_empty()
        || study.idea_principal.trim().is_empty()
        || study.para_memorizar.texto.trim().is_empty()
    {
        bail!("youth title, idea principal and memorization text are required");
    }
    if study.propositos.len() != 3 || study.propositos.iter().any(|s| s.trim().is_empty()) {
        bail!("youth requires three nonempty purposes");
    }
    if study.lectura.cita.trim().is_empty() || study.lectura_packs().is_empty() {
        bail!("youth lectura requires a citation and verses");
    }
    for (name, packs) in [
        ("comentario", study.comentario_packs()),
        ("introduccion", study.intro_packs()),
        ("conclusion", study.conclusion_packs()),
    ] {
        if packs.is_empty() || packs.iter().any(|s| s.trim().is_empty()) {
            bail!("youth {name} is incomplete");
        }
    }
    if study.puntos.len() != 3 {
        bail!("youth requires three development points");
    }
    for (index, point) in study.puntos.iter().enumerate() {
        scripture_blocks(&point.rango, &point.punto_texto_packs().concat())?;
        if point.n != index as u32 + 1
            || point.titulo.trim().is_empty()
            || point.rango.trim().is_empty()
            || point.punto_texto_packs().is_empty()
        {
            bail!(
                "youth point {} has missing title, citation or verses",
                index + 1
            );
        }
        for block in [&point.a, &point.b] {
            if block.titulo.trim().is_empty()
                || block.ab_packs().is_empty()
                || block.ab_packs().iter().any(|s| s.trim().is_empty())
            {
                bail!("youth point {} has incomplete A/B content", point.n);
            }
        }
    }
    if study.section_images.len() != 3 {
        bail!("youth requires three section images");
    }
    let root = paths::project_root()?;
    let images: Vec<_> = study
        .section_images
        .iter()
        .map(|p| {
            let path = PathBuf::from(p);
            if path.is_absolute() {
                path
            } else {
                root.join(path)
            }
        })
        .collect();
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
    fn sample() -> Study {
        serde_json::from_value(serde_json::json!({
            "numero":10, "titulo":"Prueba", "base_biblica":["Mateo 13:44"],
            "lectura":{"cita":"Mateo 13:44", "versiculos":["44 Un versículo completo."]},
            "propositos":["Uno","Dos","Tres"], "idea_principal":"Idea",
            "para_memorizar":{"texto":"Texto","cita":"Mateo 13:44"},
            "comentario_slides":["Primera frase.","Segunda frase."],
            "introduccion":"Introducción íntegra.", "conclusion":"Conclusión íntegra.",
            "puntos": (1..=3).map(|n| serde_json::json!({
                "n":n,"titulo":format!("Tema {n}"),"rango":"Mateo 13:44",
                "texto_biblico":["44 Un versículo completo."],
                "A":{"titulo":"Punto A","cuerpo":"Contenido A."},
                "B":{"titulo":"Punto B","cuerpo":"Contenido B."}
            })).collect::<Vec<_>>(),
            "section_images":["a.png","b.png","c.png"],
            "proximo":{"numero":11,"titulo":"Siguiente","base_biblica":["Mateo 18:23-35"]}
        }))
        .unwrap()
    }
    #[test]
    fn legacy_numeric_verses_keep_separate_passages_in_the_same_chapter() {
        let mut study = sample();
        study.lectura.cita = "2 Reyes 4:18-21; 2 Reyes 4:32-34; 2 Reyes 4:35-36".into();
        study.lectura.versiculos = [18,19,20,21,32,33,34,35,36].iter().map(|n| format!("{n} Texto." )).collect();
        study.lectura_slides = None;
        let blocks = reading_blocks(&study).unwrap();
        assert_eq!(blocks.iter().map(|b| b.versiculos.len()).collect::<Vec<_>>(), vec![4,3,2]);
    }

    #[test]
    fn independent_readings_roundtrip_and_legacy_markers_group_correctly() {
        let mut study = sample();
        study.lectura.cita = "Mateo 13:44-46; Filipenses 3:7,8; Lucas 18:18,22,23".into();
        study.lectura.versiculos = vec!["Mateo 13:44 Primero.", "45 Segundo.", "46 Tercero.",
            "Filipenses 3:7 Cuarto.", "8 Quinto.", "Lucas 18:18 Sexto.", "22 Séptimo.", "23 Octavo."]
            .into_iter().map(str::to_owned).collect();
        study.lectura_slides = None;
        let blocks = reading_blocks(&study).unwrap();
        assert_eq!(blocks.iter().map(|b| b.versiculos.len()).collect::<Vec<_>>(), vec![3, 2, 3]);
        assert_eq!(blocks.iter().flat_map(|b| b.versiculos.clone()).collect::<Vec<_>>(), study.lectura.versiculos);
        study.lectura_bloques = blocks;
        let temp = tempfile::tempdir().unwrap();
        write_at(&study, temp.path()).unwrap();
        assert!(temp.path().join("02-lectura/block-03.txt").is_file());
        let loaded = load(temp.path()).unwrap();
        let result = reading_blocks(&loaded).unwrap();
        assert_eq!(result.len(), 3);
        assert_eq!(result[1].cita, "Filipenses 3:7,8");
        assert_eq!(result[2].versiculos, study.lectura_bloques[2].versiculos);
    }

    #[test]
    fn text_folder_roundtrip_preserves_content_and_edits() {
        let temp = tempfile::tempdir().unwrap();
        let study = sample();
        write_at(&study, temp.path()).unwrap();
        let loaded = load(temp.path()).unwrap();
        assert_eq!(
            loaded.comentario.as_deref(),
            Some("Primera frase.\n\nSegunda frase.")
        );
        assert_eq!(loaded.lectura.versiculos, study.lectura.versiculos);
        assert_eq!(loaded.puntos[2].b.cuerpo, study.puntos[2].b.cuerpo);
        let file = temp.path().join("06-comentario/body.txt");
        fs::write(&file, "Corrección del usuario.").unwrap();
        write_at(&study, temp.path()).unwrap();
        assert_eq!(
            load(temp.path()).unwrap().comentario.as_deref(),
            Some("Corrección del usuario.")
        );
    }
    #[test]
    fn incomplete_folder_does_not_silently_use_json_fields() {
        let temp = tempfile::tempdir().unwrap();
        write_at(&sample(), temp.path()).unwrap();
        fs::remove_file(temp.path().join("09-tema-1-A/body.txt")).unwrap();
        assert!(load(temp.path()).is_err());
    }
}
