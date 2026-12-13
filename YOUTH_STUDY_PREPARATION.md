# Youth study preparation and build

Youth uses its own template and three content pages per study. Verify printed
study numbers, titles and page order before extraction. The next title page
supplies Próximo, including a title-only sheet at the end of the PDF.

Transcribe Spanish verbatim and join text across columns and pages. Exclude
Ideas para el maestro, Preguntas de reflexión and Para la próxima semana.

## Source folders

Source lives under studies/youth/N with manifest.toml and images/.
Numbered folders are 01-title, 02-lectura, 03-propositos, 04-idea-principal,
05-para-memorizar, 06-comentario, 07-introduccion, then tema-1, tema-1-A,
tema-1-B, tema-2, tema-2-A, tema-2-B, tema-3, tema-3-A, tema-3-B,
conclusion and proximo, numbered sequentially.

Title uses title.txt and base_biblica.txt. Lectura uses one file per printed
passage: block-01.txt, block-02.txt, etc., each with CITA: on the first line and
one complete verse per following line. Each passage starts a separate section
with its own citation; continuations have verses only. Never combine all books
or chapters into a single citation header. JSON may supply lectura_bloques, an
array of {cita, versiculos}, alongside the legacy lectura field. Propósitos and
Idea Principal use content.txt. Para Memorizar uses texto.txt and cita.txt.
Comentario, Introducción and Conclusión use body.txt. Tema headers use header.txt
with TITULO: and RANGO:, plus texto-biblico.txt in the Lectura passage format.
A/B folders use title.txt and body.txt. Próximo uses numero.txt, title.txt and
base_biblica.txt. Images are section1.png, section2.png and section3.png.
Optional images/paths.txt preserves custom image paths, one per line.

Manifest fields are numero, titulo, base_biblica (an array), omit_proximo,
audience = "youth", and optional template. The title folder is authoritative
for title and citation edits. Existing single-file youth JSON stays supported.

## CLI commands

Validate source and three-page scan coverage:

    lamad validate-content -n 10 --audience youth --pdf "scans/Study 10-12.pdf" --first-page 1

Build PowerPoint and PDF:

    lamad build -n 10 --audience youth

Resume from source folders with scan verification:

    lamad prepare --pdf "scans/Study 10-12.pdf" --from 10 -n 10 --audience youth -g

After manually editing PowerPoint, re-export the PDF:

    lamad export-pdf -n 10 --audience youth

For studies 11 and 12 in this scan, coverage starts at PDF sheets 4 and 7.
Verify printed numbers independently. The final title-only sheet supplies
Próximo for study 12.

## Outputs and verification

The configured output resolves to the Youth sibling of Adult. Each study has
powerpoint/ and pdf/ only. Internal reports live under
generated/youth-reports/<deck basename>/. build.json records building,
powerpoint_validated, pdf_failed or complete. Export checks PDF page count and
extractable text and saves bounding-box evidence in the same internal folder. Youth rebuilds
export a uniquely named temporary snapshot to avoid stale open PowerPoint copies,
and check that each independent reading citation appears in the PDF. Scan validation writes
generated/youth-coverage/N/coverage.json. Explicit --force-prepare retains the previous
section tree in a previous-youth-sections-* folder before replacement. Inspect the
actual PDF for appearance and source wording. A failed export returns an error
and can be retried using the saved PowerPoint.

Keep the youth master unchanged. Check Propósitos at 36pt, the actual
memorization citation, Times New Roman 42pt Conclusión, whole verses, readable
section headings and three unique scenic images. Compare every section's last
sentence against the scan and check text stays above the logo. Review study 10
before generating 11 and 12.

Body packing measures the actual youth font and logo position. It merges sparse
supplied breaks, packs whole sentences, and adjusts Comentario/Introducción/A-B
body type within 36–42pt as needed (a tiny final sentence may require a further
measured adjustment). The exported PDF is checked against each body logo floor.
Reading sections, artwork, and the fixed 42pt Conclusión stay independent.

Lectura and every Texto Bíblico use the same passage separation and page creation
path. A TEMA's scenic range remains complete, but its scripture pages split each
printed citation into an independent passage. Texto packs whole verses at 40–44pt.
Quality gates audit actual slide paragraphs for unnecessary continuations and
actual PDF scripture sections in order, word for word, against source verses.
Combined/repeated citations, missing/duplicated words and split verses fail the
build. Regression tests deliberately inject these errors and require rejection.

The mandatory density audit reads actual generated XML for body and scripture
slides, rejecting a continuation whose next sentence/verse still fits. PDF
content auditing also compares every body section verbatim against source.
Texto measurements use the template’s Calibri font; Lectura uses Arial. Tests
inject missing/repeated body text and sparse body slides as well as verse errors.

Long scenic titles obey both measured geometry and the existing title-length
font cap. Scenic title/citation colors are selected from their actual image
bands. Propósitos stays at 36pt: cached SmartArt text frames use the full card
interior, taller text reflows the staircase and its arrows within the slide,
and exported words must clear their card borders and every decorative arrow.

Once the input PDF is archived under scans/complete/, regenerate from the
prepared folders with `lamad build -n N --audience youth`; `prepare` deliberately
rejects completed scans. `validate-content --pdf scans/complete/... --first-page`
can still verify the original scan. Keep content preparation separate from
repeatable local builds so no cloud extraction is needed for a rebuild.
