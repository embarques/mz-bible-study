//! Adult study builder — master template with dynamic slide allocation
//! for Lectura, Texto Bíblico, and A/B body packs (duplicate prototypes
//! when JSON has more slides than the gold layout).

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde_json::Value;

use super::definicion_card::{definicion_card_page, DEFINICION_ROWS};
use crate::build::adult::ooxml::{
    apply_scenic_image, convert_video_tema_to_image_layout, ensure_intro_body_logo,
    remove_orphan_videos, set_ab_body_slide, set_ab_title_header,
    set_definicion_image, set_ensenanza_datos, set_intro_body, set_tema_header_image,
    set_title_or_proximo, ScenicLayout, AB_BODY, INTRO_BODY,
};
use crate::build::ooxml::{self, VerseKind};
use crate::build::ooxml::verses::expand_glued_verses;
use crate::job::Audience;
use crate::model::adult_study::{tema_label, AdultStudy, TemaAdult};
use crate::model::study::VERSE_BUDGET;
use crate::pack;
use crate::paths;

const ADULT_SLIDE_COUNT: u32 = 62;
/// Prototype lectura antifonal slides in the adult master template.
const LECTURA_PROTOS: [u32; 4] = [2, 3, 4, 5];
/// First non-lectura slide after the template lectura block.
const AFTER_LECTURA: u32 = 6;
const INTRO_HEADER_SLIDE: u32 = 9;
/// Intro body prototypes (template slides 10–13). Extra packs duplicate slide 10.
const INTRO_BODY_PROTOS: [u32; 4] = [10, 11, 12, 13];
/// Lectura Antifonal pack budget — **same as youth** (`VERSE_BUDGET` = 280).
/// Whole verses only; if the next verse would overflow the panel, start a
/// new slide. Do not raise this — 400 dumped Mateo 6:1–4 onto one slide and
/// clipped mid-line at the bottom (HARD: never overflow).
const ADULT_LECTURA_BUDGET: usize = VERSE_BUDGET;

/// Prototype slides for dynamic tema / punto allocation (clone these; do not
/// invent layouts). Video tema headers 29/44 are converted to match slide 14.
const PROTO_TEMA_HEADER: u32 = 14;
const PROTO_DEFINICION: u32 = 15;
const PROTO_AB_TITLE: u32 = 16;
const PROTO_TEXTO: u32 = 17;
const PROTO_AB_BODIES: [u32; 4] = [18, 19, 20, 21];
/// Legacy video-poster tema headers — convert once so unused parts stay clean.
const VIDEO_TEMA_HEADERS: [u32; 2] = [29, 44];

/// Build an adult study deck from JSON + the adult master template.
pub fn build_study(
    study_path: &Path,
    output: &Path,
    template: Option<&Path>,
    export_pdf: bool,
) -> Result<PathBuf> {
    let study_path = study_path
        .canonicalize()
        .with_context(|| format!("study JSON not found: {}", study_path.display()))?;
    let text = std::fs::read_to_string(&study_path)
        .with_context(|| format!("read {}", study_path.display()))?;
    let study: AdultStudy = serde_json::from_str(&text)
        .with_context(|| format!("parse adult study JSON: {}", study_path.display()))?;
    build_from_model(&study, output, template, export_pdf)
}

/// Build an adult deck from an in-memory [`AdultStudy`] (section-folder path).
pub fn build_from_model(
    study: &AdultStudy,
    output: &Path,
    template: Option<&Path>,
    export_pdf: bool,
) -> Result<PathBuf> {
    let output = if output.is_absolute() {
        output.to_path_buf()
    } else {
        std::env::current_dir()?.join(output)
    };

    let root = paths::project_root()?;
    let base_pptx = if let Some(t) = template {
        t.to_path_buf()
    } else if let Some(t) = &study.template {
        let p = PathBuf::from(t);
        if p.is_absolute() {
            p
        } else {
            root.join(p)
        }
    } else {
        paths::master_template(Audience::Adult)?
    };
    if !base_pptx.is_file() {
        bail!("adult template not found: {}", base_pptx.display());
    }

    let numero = study.numero_string();
    let work = paths::generated_dir()?.join(format!("build-adult-{numero}"));

    ooxml::unzip_pptx(&base_pptx, &work)?;
    ooxml::fix_package_ns0(&work)?;
    ooxml::fix_notes_slide_rels(&work)?;
    let order = apply_adult_study(&work, study)?;
    ooxml::set_active_order(&work, &order)?;
    ooxml::fix_package_ns_prefixes(&work)?;

    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("mkdir {}", parent.display()))?;
    }
    ooxml::zip_pptx(&work, &output)?;
    crate::progress::phase(format!("wrote {}", output.display()));

    crate::progress::phase("validating PPTX…");
    crate::validate::validate_pptx(&output)
        .context("validation failed — not exporting PDF")?;

    if export_pdf {
        if cfg!(target_os = "macos") {
            let spin = crate::progress::Spinner::start(
                "Exporting PDF via PowerPoint (this can take a minute)…",
            );
            match crate::export::export_one(&output) {
                Ok(pdf) => spin.succeed(format!(
                    "PDF {}",
                    pdf.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("exported")
                )),
                Err(e) => {
                    spin.fail("PDF export failed");
                    crate::progress::warn(format!(
                        "PPTX is ready; PDF export failed ({e:#}). \
                         Re-run: lamad export-pdf \"{}\"",
                        output.display()
                    ));
                }
            }
        } else {
            eprintln!(
                "note: skipping PDF export (requires macOS + PowerPoint). \
                 PPTX is ready; export later with: lamad export-pdf \"{}\"",
                output.display()
            );
        }
    }

    Ok(output)
}

pub fn apply_adult_study(build: &Path, study: &AdultStudy) -> Result<Vec<u32>> {
    validate_counts(study)?;

    let diagrams = build.join("ppt").join("diagrams");

    set_title_or_proximo(
        &ooxml::slide_path(build, 1),
        &study.numero_string(),
        &study.titulo,
        &study.base_biblica_lines(),
    )?;

    let lectura_packs = lectura_antifonal_packs(study)?;
    if lectura_packs.is_empty() {
        bail!("lectura_antifonal produced no verse packs");
    }
    let lectura_nums = allocate_lectura_slides(build, lectura_packs.len())?;
    for ((verses, cite), &slide_n) in lectura_packs.iter().zip(lectura_nums.iter()) {
        ooxml::set_verses(
            &ooxml::slide_path(build, slide_n),
            verses,
            cite.as_deref(),
            VerseKind::Lectura,
        )?;
    }

    // Title → lectura → fixed mid block through intro header → dynamic
    // intro bodies → temas (dynamic Texto + A/B bodies) → próximo.
    let mut order = vec![1u32];
    order.extend(&lectura_nums);
    order.extend(AFTER_LECTURA..=INTRO_HEADER_SLIDE);

    if study.objetivos.len() != 3 {
        bail!("objetivos must have 3 entries, got {}", study.objetivos.len());
    }
    // Fill by SmartArt srcOrd (visual cascade), not document order — and shrink
    // fonts so long Spanish objectives stay inside the blue boxes.
    super::diagrams::set_objetivos(
        &diagrams.join("data1.xml"),
        &diagrams.join("drawing1.xml"),
        &study.objetivos,
    )?;

    super::diagrams::set_pensamiento_aureo(
        &diagrams.join("data2.xml"),
        &diagrams.join("drawing2.xml"),
        study.pensamiento_central.trim(),
        &study.texto_aureo_quote(),
        &study.texto_aureo_cita_plain(),
    )?;

    set_ensenanza_datos(
        &ooxml::slide_path(build, 8),
        &study.ensenanza,
        &study.datos_generales,
    )?;

    if study.introduccion_slides.is_empty() {
        bail!("introduccion_slides must have at least one paragraph");
    }
    let intro_packs = INTRO_BODY.pack(&study.introduccion_slides);
    if intro_packs.is_empty() {
        bail!("introduccion_slides rebalance produced no packs");
    }
    if intro_packs.len() != study.introduccion_slides.len() {
        crate::progress::info(format!(
            "introducción: rebalanced {} → {} slides to fit above the logo",
            study.introduccion_slides.len(),
            intro_packs.len()
        ));
    }
    let intro_nums = allocate_body_slides(build, &INTRO_BODY_PROTOS, intro_packs.len())?;
    for (&slide_num, text) in intro_nums.iter().zip(intro_packs.iter()) {
        let path = ooxml::slide_path(build, slide_num);
        set_intro_body(&path, text)?;
        // Adult intro body prototypes lack the Mount Zion logo; youth has it.
        // Copy youth bottom-right logo onto intro body slides only.
        ensure_intro_body_logo(build, slide_num, &youth_intro_logo_path()?)?;
    }
    order.extend(&intro_nums);

    // Legacy video-poster tema headers → still-image layout (slide 14) so
    // unused template parts stay clean. Stripping video XML in place triggers Repair.
    for &vh in &VIDEO_TEMA_HEADERS {
        convert_video_tema_to_image_layout(build, vh, PROTO_TEMA_HEADER)?;
    }
    remove_orphan_videos(build)?;

    // Intro scenic (if any) before temas; tema/punto scenic applied as slides allocate.
    apply_intro_scenic(build, study)?;

    if study.temas.is_empty() {
        bail!("expected at least 1 tema, got 0");
    }
    let mut image_slides = Vec::new();
    let mut ab_image_i = 0usize;
    for (idx, tema) in study.temas.iter().enumerate() {
        fill_tema(
            build,
            idx,
            tema,
            study,
            &mut order,
            &mut image_slides,
            &mut ab_image_i,
        )?;
    }

    let prox_base = study
        .proximo
        .base_biblica
        .as_ref()
        .map(|b| b.as_lines())
        .unwrap_or_default();
    set_title_or_proximo(
        &ooxml::slide_path(build, ADULT_SLIDE_COUNT),
        &study.proximo.numero.to_string(),
        &study.proximo.titulo,
        &prox_base,
    )?;
    order.push(ADULT_SLIDE_COUNT);

    crate::build::qc_deck(build, &order, &image_slides, Audience::Adult)?;

    crate::progress::ok(format!("Filled adult deck with {} slides", order.len()));
    Ok(order)
}

fn validate_counts(study: &AdultStudy) -> Result<()> {
    if study.lectura_antifonal.is_empty() {
        bail!("lectura_antifonal must have at least one passage");
    }
    if study.temas.is_empty() {
        bail!("expected at least 1 tema");
    }
    for (idx, tema) in study.temas.iter().enumerate() {
        let n = idx + 1;
        if tema.puntos.is_empty() {
            bail!("tema {n} has no puntos (need A…N lettered points)");
        }
        for p in &tema.puntos {
            if p.texto_slides.is_empty() {
                bail!(
                    "tema {n} point {} has empty texto_slides — agent must pack body paragraphs",
                    p.letra
                );
            }
        }
    }
    if let Some(scenic) = study.scenic_images.as_ref() {
        if scenic.tema.len() != study.temas.len() {
            bail!(
                "scenic_images.tema must have {} paths, got {}",
                study.temas.len(),
                scenic.tema.len()
            );
        }
        let ab_needed = study.punto_count();
        if scenic.ab.len() != ab_needed {
            bail!(
                "scenic_images.ab must have {ab_needed} paths (one per punto), got {}",
                scenic.ab.len()
            );
        }
        // Intro + every TEMA + every A/B scenic must be distinct files/bytes.
        let mut scenic_paths: Vec<PathBuf> = Vec::new();
        scenic_paths.push(resolve_study_path(&scenic.intro_header)?);
        for p in &scenic.tema {
            scenic_paths.push(resolve_study_path(p)?);
        }
        for p in &scenic.ab {
            scenic_paths.push(resolve_study_path(p)?);
        }
        crate::build::assert_unique_image_files(&scenic_paths, "adult scenic_images")?;
    }
    if let Some(imgs) = study.definicion_images.as_ref() {
        if imgs.len() != study.temas.len() {
            bail!(
                "definicion_images must have {} paths (one per tema), got {}",
                study.temas.len(),
                imgs.len()
            );
        }
    }
    Ok(())
}

type ScripturePage = (Vec<String>, Option<String>);

/// Same rules as youth Lectura Bíblica colours/structure, with an
/// adult denser pack budget (see [`ADULT_LECTURA_BUDGET`]). Consecutive
/// JSON passages that share the same `cita` are merged before packing so
/// continuation slides do not repeat the citation title.
fn lectura_antifonal_packs(study: &AdultStudy) -> Result<Vec<ScripturePage>> {
    let mut passages: Vec<(String, Vec<String>)> = Vec::new();
    for block in &study.lectura_antifonal {
        let cite_key = block.cita.trim().trim_end_matches(';').trim().to_string();
        let expanded = expand_glued_verses(&block.versiculos);
        if let Some(last) = passages.last_mut() {
            if last.0.eq_ignore_ascii_case(&cite_key) {
                last.1.extend(expanded);
                continue;
            }
        }
        passages.push((cite_key, expanded));
    }

    let mut out = Vec::new();
    for (cita, verses) in passages {
        out.extend(passage_pages(&cita, &verses, ADULT_LECTURA_BUDGET)?);
    }
    Ok(out)
}

/// Resolve chapter-only references before splitting. Keep the printed
/// chapter:verse marker on the first verse of a new adult passage.
fn passage_pages(citation: &str, verses: &[String], budget: usize) -> Result<Vec<ScripturePage>> {
    let reference = regex::Regex::new(r"^(?:(.+?)\s+)?(\d+:.*)$")?;
    let mut book = "";
    let mut citations = Vec::new();
    for part in citation.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(caps) = reference.captures(part) {
            if let Some(name) = caps.get(1) {
                book = name.as_str();
            }
            citations.push(format!("{book} {}", &caps[2]).trim().to_owned());
        } else {
            citations.push(part.to_owned());
        }
    }
    let blocks = crate::content::youth_sections::scripture_blocks(&citations.join("; "), verses)?;
    let mut pages = Vec::new();
    for block in blocks {
        let mut heading = Some(block.cita);
        for group in pack::pack_verses(&block.versiculos, budget) {
            pages.push((group, heading.take()));
        }
    }
    Ok(pages)
}

/// Reuse template slides 2–5; duplicate slide 2 when more packs are needed
/// (youth allocate pattern). Unused prototype slides stay on disk but drop
/// out of `sldIdLst`.
fn allocate_lectura_slides(build: &Path, count: usize) -> Result<Vec<u32>> {
    let mut nums = Vec::with_capacity(count);
    for i in 0..count {
        if i < LECTURA_PROTOS.len() {
            nums.push(LECTURA_PROTOS[i]);
        } else {
            nums.push(ooxml::duplicate_slide(build, LECTURA_PROTOS[0])?);
        }
    }
    Ok(nums)
}

fn fill_tema(
    build: &Path,
    idx: usize,
    tema: &TemaAdult,
    study: &AdultStudy,
    order: &mut Vec<u32>,
    image_slides: &mut Vec<u32>,
    ab_image_i: &mut usize,
) -> Result<()> {
    let label = tema_label(idx);
    let layout = ScenicLayout::for_study(&study.numero_string());
    let header = if idx == 0 {
        PROTO_TEMA_HEADER
    } else {
        ooxml::duplicate_slide(build, PROTO_TEMA_HEADER)?
    };
    if let Some(scenic) = study.scenic_images.as_ref() {
        apply_scenic_image(build, header, &resolve_study_path(&scenic.tema[idx])?, true)?;
    }
    // Gold 8: `TEMA I - LAS COSAS…` — label carries the Roman; strip `I.` from titulo.
    let tema_title = strip_tema_roman_prefix(&tema.titulo);
    set_tema_header_image(
        &ooxml::slide_path(build, header),
        &label,
        &tema_title,
        &tema.rango,
        layout,
    )?;
    order.push(header);
    image_slides.push(header);

    // Only emit a Definición slide when the printed study has a box AND a
    // QC-passing card PNG. Stubs / missing cards omit the slide (warn) so
    // prepare can finish; fill via local gold bake or `--gen-definicion`
    // (OpenAI only when openai_api_key is set).
    if !tema.definiciones.is_empty() {
        let img_path = study
            .definicion_images
            .as_ref()
            .and_then(|imgs| imgs.get(idx))
            .map(|p| resolve_study_path(p))
            .transpose()?;
        if let Some(first) = img_path {
            for (page, definitions) in tema.definiciones.chunks(DEFINICION_ROWS).enumerate() {
                let path = definicion_card_page(&first, page);
                crate::build::adult::assert_study_definicion_card(
                    &path,
                    definitions.iter().map(|d| (d.termino.as_str(), d.texto.as_str())),
                )?;
                let def_slide = if idx == 0 && page == 0 {
                    PROTO_DEFINICION
                } else {
                    ooxml::duplicate_slide(build, PROTO_DEFINICION)?
                };
                set_definicion_image(build, def_slide, &path)?;
                order.push(def_slide);
            }
        } else {
            crate::progress::warn(format!(
                "omitting Definición slide for tema {} — card not ready \
                 (later: `lamad prepare -n {{N}} --audience adult --gen-definicion`)",
                idx + 1
            ));
        }
    }

    let point_n = idx + 1;
    for (p_i, punto) in tema.puntos.iter().enumerate() {
        let use_proto = idx == 0 && p_i == 0;
        let title_slide = if use_proto {
            PROTO_AB_TITLE
        } else {
            ooxml::duplicate_slide(build, PROTO_AB_TITLE)?
        };
        let texto_proto = if use_proto {
            PROTO_TEXTO
        } else {
            // First texto of each punto chain: duplicate proto once as base.
            ooxml::duplicate_slide(build, PROTO_TEXTO)?
        };
        let body_protos: Vec<u32> = if use_proto {
            PROTO_AB_BODIES.to_vec()
        } else {
            vec![ooxml::duplicate_slide(build, PROTO_AB_BODIES[0])?]
        };

        if let Some(scenic) = study.scenic_images.as_ref() {
            let path = scenic
                .ab
                .get(*ab_image_i)
                .with_context(|| format!("scenic_images.ab missing index {ab_image_i}"))?;
            apply_scenic_image(build, title_slide, &resolve_study_path(path)?, true)?;
            *ab_image_i += 1;
        }

        fill_ab_block(
            build,
            point_n,
            &punto.letra,
            &punto.as_bloque(),
            punto.citation_only,
            &tema.rango,
            title_slide,
            texto_proto,
            &body_protos,
            layout,
            order,
            image_slides,
        )?;
    }
    Ok(())
}

fn fill_ab_block(
    build: &Path,
    point: usize,
    letter: &str,
    block: &crate::model::adult_study::BloqueAdult,
    citation_only: bool,
    tema_rango: &str,
    title_slide: u32,
    texto_proto: u32,
    body_slides: &[u32],
    layout: ScenicLayout,
    order: &mut Vec<u32>,
    image_slides: &mut Vec<u32>,
) -> Result<()> {
    let label = format!("{point}.{letter}");
    // Builder already prefixes `{N}.{Letter} - `.
    // Strip agent leftovers: `A. …`, `2.A- …`, trailing `(6:12)`.
    let titulo = sanitize_ab_point_titulo(&block.titulo);
    if block.texto_biblico.cita.trim().is_empty()
        || (block.texto_biblico.versiculos.is_empty() != citation_only)
    {
        bail!(
            "{label}: texto_biblico missing section verses — each A/B point needs its own \
             cita + verses (gold estudio 8). TEMA rango `{tema_rango}` is for the TEMA image \
             only; do not reuse it as every point’s Texto Bíblico."
        );
    }
    // Same cita on A/B image chrome and Texto Bíblico (section-only, not tema rango).
    let section_cita = block.texto_biblico.cita.trim();
    if cites_match(section_cita, tema_rango) {
        bail!(
            "{label}: texto_biblico.cita `{section_cita}` is the full TEMA rango — gold 8 \
             requires the section verse only on A/B image + Texto Bíblico (e.g. `2 Samuel 6:1,2` \
             not `2 Samuel 6:1-11`). Fix the point’s texto-biblico.txt / JSON."
        );
    }
    set_ab_title_header(
        &ooxml::slide_path(build, title_slide),
        &label,
        &titulo,
        section_cita,
        layout,
    )?;
    order.push(title_slide);
    image_slides.push(title_slide);

    if !citation_only {
        let packs = texto_biblico_packs(&block.texto_biblico)?;
        if packs.is_empty() {
            bail!("{label} texto_biblico produced no verse packs");
        }
        let texto_nums = allocate_from_proto(build, texto_proto, packs.len())?;
        for ((verses, cite), &slide_n) in packs.iter().zip(texto_nums.iter()) {
            ooxml::set_verses(
                &ooxml::slide_path(build, slide_n),
                verses,
                cite.as_deref(),
                VerseKind::Texto,
            )?;
        }
        order.extend(&texto_nums);
    }

    let body_title = format!("{label} - {titulo}");
    let body_packs = AB_BODY.pack(&block.texto_slides);
    if body_packs.is_empty() {
        bail!("{label} texto_slides rebalance produced no packs");
    }
    if body_packs.len() != block.texto_slides.len() {
        crate::progress::info(format!(
            "{label} body: rebalanced {} → {} slides to fit above the logo",
            block.texto_slides.len(),
            body_packs.len()
        ));
    }
    let body_nums = allocate_body_slides(build, body_slides, body_packs.len())?;
    let logo = youth_intro_logo_path()?;
    for (&slide_n, text) in body_nums.iter().zip(body_packs.iter()) {
        set_ab_body_slide(&ooxml::slide_path(build, slide_n), &body_title, text)?;
        // Adult A/B body prototypes lack Mount Zion logo (same as intro).
        ensure_intro_body_logo(build, slide_n, &logo)?;
        order.push(slide_n);
    }
    Ok(())
}

fn texto_biblico_packs(
    passage: &crate::model::study::Lectura,
) -> Result<Vec<ScripturePage>> {
    let expanded = expand_glued_verses(&passage.versiculos);
    passage_pages(&passage.cita, &expanded, VERSE_BUDGET)
}

fn allocate_from_proto(build: &Path, proto: u32, count: usize) -> Result<Vec<u32>> {
    if count == 0 {
        bail!("allocate_from_proto requires count >= 1");
    }
    let mut nums = Vec::with_capacity(count);
    nums.push(proto);
    for _ in 1..count {
        nums.push(ooxml::duplicate_slide(build, proto)?);
    }
    Ok(nums)
}

/// Reuse template A/B body prototypes in order; duplicate the first when JSON
/// has more slides than the gold layout (same idea as Lectura / Texto packs).
/// Unused prototype slides stay on disk but are omitted from `order`.
fn allocate_body_slides(build: &Path, protos: &[u32], count: usize) -> Result<Vec<u32>> {
    if count == 0 {
        bail!("allocate_body_slides requires count >= 1");
    }
    if protos.is_empty() {
        bail!("allocate_body_slides needs at least one prototype slide");
    }
    let mut nums = Vec::with_capacity(count);
    for i in 0..count {
        if i < protos.len() {
            nums.push(protos[i]);
        } else {
            nums.push(ooxml::duplicate_slide(build, protos[0])?);
        }
    }
    Ok(nums)
}

fn resolve_study_path(p: &str) -> Result<PathBuf> {
    let path = PathBuf::from(p);
    if path.is_absolute() {
        return Ok(path);
    }
    let root = paths::project_root()?;
    Ok(root.join(path))
}

/// Mount Zion logo used on youth intro body slides (`ppt/media/image1.png`).
fn youth_intro_logo_path() -> Result<PathBuf> {
    let root = paths::project_root()?;
    // Prefer extracted copy next to adult assets; fall back to unpacking youth template.
    let cached = root.join("lamad-cli/template/adult/assets/mz-logo.png");
    if cached.is_file() {
        return Ok(cached);
    }
    let studies_copy = root.join("studies/adult/24/mz-logo.png");
    if studies_copy.is_file() {
        return Ok(studies_copy);
    }
    // Last resort: extract from youth master template into adult assets.
    let youth_pptx = root.join("template/youth/master-template.pptx");
    if !youth_pptx.is_file() {
        bail!(
            "youth logo not found (expected {} or {})",
            cached.display(),
            youth_pptx.display()
        );
    }
    if let Some(parent) = cached.parent() {
        std::fs::create_dir_all(parent)?;
    }
    extract_media_from_pptx(&youth_pptx, "ppt/media/image1.png", &cached)?;
    Ok(cached)
}

fn extract_media_from_pptx(pptx: &Path, inner: &str, dest: &Path) -> Result<()> {
    use std::io::Read;
    let file = std::fs::File::open(pptx).with_context(|| format!("open {}", pptx.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).with_context(|| format!("zip {}", pptx.display()))?;
    let mut entry = archive
        .by_name(inner)
        .with_context(|| format!("missing {inner} in {}", pptx.display()))?;
    let mut buf = Vec::new();
    entry
        .read_to_end(&mut buf)
        .with_context(|| format!("read {inner}"))?;
    std::fs::write(dest, buf).with_context(|| format!("write {}", dest.display()))?;
    Ok(())
}

/// Swap intro scenic art (tema/punto scenic applied during `fill_tema`).
fn apply_intro_scenic(build: &Path, study: &AdultStudy) -> Result<()> {
    let Some(scenic) = study.scenic_images.as_ref() else {
        eprintln!("warning: no scenic_images — image slides keep template art (may be inset)");
        return Ok(());
    };
    apply_scenic_image(
        build,
        INTRO_HEADER_SLIDE,
        &resolve_study_path(&scenic.intro_header)?,
        true,
    )?;
    Ok(())
}

pub fn apply_adult_study_value(build: &Path, study: &Value) -> Result<Vec<u32>> {
    let study: AdultStudy = serde_json::from_value(study.clone())
        .context("study JSON does not match adult shape (see model::adult_study::AdultStudy)")?;
    apply_adult_study(build, &study)
}

/// A/B body + image titles: plain Spanish only.
///
/// Builder adds `{N}.{Letter} - ` itself. Agents often leave `A. … (6:12)` or
/// nested `2.A- …` — strip those so we never ship `2.A - A. Title (6:12).`.
fn sanitize_ab_point_titulo(raw: &str) -> String {
    use regex::Regex;
    let point = Regex::new(r"(?i)^\d+\.[A-Z]\s*[-–—]?\s*").unwrap();
    let letter = Regex::new(r"(?i)^[A-Z]\.\s*").unwrap();
    let verse_paren = Regex::new(r"\s*\(\s*\d+(?:\s*[,:\-–—]\s*\d+)*\s*\)\s*\.?\s*$").unwrap();
    let mut t = raw.trim().to_string();
    for _ in 0..6 {
        let before = t.clone();
        t = point.replace(&t, "").into_owned();
        t = letter.replace(t.trim_start(), "").into_owned();
        t = verse_paren.replace(t.trim_end(), "").into_owned();
        t = t.trim().trim_end_matches('.').trim().to_string();
        if t == before {
            break;
        }
    }
    t
}

/// Drop leading `I.` / `II.` / `III.` from tema titulo — `TEMA I` is already in the label.
fn strip_tema_roman_prefix(titulo: &str) -> String {
    use regex::Regex;
    let re = Regex::new(r"(?i)^(?:(?:I{1,3}|IV|VI{0,3}|IX|X)\.|\d+\s*[-.–])\s*").unwrap();
    re.replace(titulo.trim(), "").into_owned().trim().to_string()
}

/// True when point cita is the **same** string as tema rango (tema-wide inject bug).
/// Section cites that are a subset (e.g. `28:8` vs `28:8-10`) are fine.
fn cites_match(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(|c| c.to_lowercase())
            .collect::<String>()
    };
    let na = norm(a);
    let nb = norm(b);
    !na.is_empty() && na == nb
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::adult_study::AdultStudy;

    #[test]
    fn sanitize_ab_titulo_strips_letter_and_verse_paren() {
        assert_eq!(
            sanitize_ab_point_titulo("A. Hacer todo con gozo y una actitud reverente (6:12)."),
            "Hacer todo con gozo y una actitud reverente"
        );
        assert_eq!(
            sanitize_ab_point_titulo("A. 2.A- Recomendaciones generales a un pueblo elegido (28:8)."),
            "Recomendaciones generales a un pueblo elegido"
        );
        assert_eq!(
            sanitize_ab_point_titulo("Dios le dio Hebrón como capital de Judá"),
            "Dios le dio Hebrón como capital de Judá"
        );
    }

    #[test]
    fn strip_tema_roman_and_cites_match_exact_only() {
        assert_eq!(
            strip_tema_roman_prefix("I. LAS COSAS DEBEN HACERSE COMO DIOS LAS ORDENA"),
            "LAS COSAS DEBEN HACERSE COMO DIOS LAS ORDENA"
        );
        assert!(cites_match("2 Samuel 6:1-11", "2 Samuel 6:1-11"));
        assert!(
            !cites_match("2 Samuel 6:1,2", "2 Samuel 6:1-11"),
            "section subset must not equal tema rango"
        );
        assert!(!cites_match("1 Crónicas 28:8", "1 Crónicas 28:8-10"));
    }

    #[test]
    fn fixture_24_deserializes() {
        let root = paths::project_root().expect("root");
        let path = root.join("lamad-cli/tests/fixtures/adult/24.json");
        let text = std::fs::read_to_string(&path).expect("read fixture");
        let study: AdultStudy = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(study.numero_string(), "24");
        assert_eq!(study.temas.len(), 3);
        assert!(!study.lectura_antifonal.is_empty());
        let packs = lectura_antifonal_packs(&study).unwrap();
        // Denser adult budget still splits long Mateo 6:1-4 across slides.
        assert!(
            packs.len() >= study.lectura_antifonal.len(),
            "expected at least one pack per passage, got {} packs from {} passages",
            packs.len(),
            study.lectura_antifonal.len()
        );
        assert!(
            packs[0]
                .1
                .as_ref()
                .map(|c| c.to_lowercase().contains("mateo"))
                .unwrap_or(false),
            "first pack should be Mateo with citation"
        );
        let mateo_count = 1 + packs
            .iter()
            .skip(1)
            .take_while(|(_, cite)| cite.is_none())
            .count();
        assert!(
            mateo_count >= 2,
            "Mateo 6:1-4 must split across slides (budget {ADULT_LECTURA_BUDGET}), got {mateo_count} pack(s)"
        );
        for (verses, _) in &packs {
            if verses.len() <= 1 {
                continue;
            }
            let len: usize = verses.iter().map(|v| v.chars().count() + 1).sum::<usize>() - 1;
            assert!(
                len <= ADULT_LECTURA_BUDGET,
                "lectura pack over budget: {len} > {ADULT_LECTURA_BUDGET}"
            );
        }
    }
}

#[cfg(test)]
mod passage_tests {
    use super::*;

    #[test]
    fn explicit_marker_wins_over_a_matching_number_in_the_previous_chapter() {
        let verses = ["1 Primero", "3 Todavía aquí", "7:3 Nuevo capítulo"].map(String::from);
        let pages = passage_pages("2 Crónicas 6:1,3; 7:3", &verses, 999).unwrap();
        assert_eq!(pages[0].0, verses[..2]);
        assert_eq!(pages[1].1.as_deref(), Some("2 Crónicas 7:3"));
    }

    #[test]
    fn adult_passages_start_on_new_pages_with_full_citations() {
        for (citation, second, marker) in [
            ("2 Crónicas 6:14-15, 19-20; 7:1, 3", "2 Crónicas 7:1, 3", "7:1"),
            ("1 Reyes 9:17-28; 2 Crónicas 8:1-10", "2 Crónicas 8:1-10", "8:1"),
        ] {
            let verses = vec!["17 Inicio".into(), "18 Sigue".into(), format!("{marker} Cambio"), "3 Fin".into()];
            let pages = passage_pages(citation, &verses, 999).unwrap();
            assert_eq!(pages.len(), 2);
            assert_eq!(pages[0].1.as_deref(), citation.split(';').next());
            assert_eq!(pages[1].1.as_deref(), Some(second));
            assert_eq!(pages[1].0, verses[2..]);
            let small = passage_pages(citation, &verses, 1).unwrap();
            assert!(small[1].1.is_none() && small[3].1.is_none());
            assert_eq!(small.into_iter().flat_map(|p| p.0).collect::<Vec<_>>(), verses);
        }
    }
}
