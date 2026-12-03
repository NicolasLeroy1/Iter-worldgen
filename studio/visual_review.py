"""Publish a self-contained HTML board beside the benchmark's rendered stage strips."""

import hashlib
import json
import shutil
from html import escape
from pathlib import Path
from urllib.parse import quote

from PIL import Image


_STYLE = """
* { box-sizing: border-box }
:root { color-scheme: light; color: #23332f; background: #f3f2eb; font: 16px/1.5 Inter, system-ui, sans-serif }
body { margin: 0 }
main { max-width: 1540px; margin: auto; padding: 2rem clamp(1rem, 3.3vw, 3.5rem) 4rem }
h1, h2, h3, p, figure, dl, ol { margin: 0 }
h1, h2, h3 { font-family: Spectral, Georgia, serif; font-weight: 500; line-height: 1.15 }
h1 { font-size: clamp(2.2rem, 4vw, 3.6rem) }
h2 { font-size: 2rem; margin: 2.4rem 0 1rem }
h3 { font-size: clamp(1.45rem, 2.2vw, 2.05rem) }
a { color: #235d4a; text-underline-offset: .2em }
a:focus-visible, select:focus-visible, textarea:focus-visible { outline: 3px solid #34785d; outline-offset: 3px }
.intro { margin: .55rem 0 1rem; color: #43574f }
nav { display: flex; flex-wrap: wrap; align-items: center; gap: .65rem 1.3rem; padding: .8rem 0; border-block: 1px solid #b9c3b9 }
nav label { display: flex; flex-wrap: wrap; align-items: center; gap: .5rem; margin-left: auto }
select, textarea { font: inherit; border: 1px solid #9caea1; border-radius: .25rem; color: inherit; background: white; padding: .4rem .55rem; max-width: 100% }
article { scroll-margin-top: 1rem; background: #fcfcf7; border: 1px solid #ccd2c7; border-radius: .55rem; padding: clamp(1rem, 2.2vw, 2rem); margin: 0 0 1.35rem }
.prompt { margin-top: .55rem; max-width: 86ch; overflow-wrap: anywhere }
.context, .metrics { color: #4a5b53; font-size: .88rem }
.context { margin-top: .4rem; max-width: 100ch }
.metrics { display: flex; gap: .2rem 1.2rem; flex-wrap: wrap; margin-top: .6rem }
.metrics div { display: flex; gap: .35rem }
.metrics dd { margin: 0; color: #263d32; font-variant-numeric: tabular-nums }
.visuals { margin: 1rem 0; min-width: 0 }
.compared { display: grid; grid-template-columns: minmax(12rem, 1fr) minmax(0, 3fr); gap: 1.2rem; align-items: start }
figure { min-width: 0 }
figcaption { margin-bottom: .35rem; font-weight: 650; font-size: .85rem }
.visuals a { display: block }
.visuals img { display: block; width: 100%; height: auto; border-radius: .25rem }
.scroll-strip { overflow-x: auto; padding-bottom: .35rem }
.strip { min-width: min(100vw, 15rem) }
.stages { padding: .4rem 0 0; list-style: none; display: grid; grid-template-columns: repeat(var(--count), minmax(0, 1fr)) }
.stages li { padding: .05rem .6rem .05rem 0; font-size: .83rem; line-height: 1.35; overflow-wrap: anywhere }
.stages li strong { display: block; font-size: .75rem; color: #4a5b53 }
.review { display: grid; grid-template-columns: minmax(9rem, 12rem) minmax(0, 40rem); gap: .6rem 1.25rem; border: 0; border-top: 1px solid #d5dad0; margin: 0; padding: .8rem 0 0 }
.review label { display: grid; align-content: start; gap: .25rem; font-size: .85rem; font-weight: 600 }
.review select, .review textarea { font-size: .95rem; font-weight: 400 }
textarea { width: 100%; min-height: 2.5rem; resize: vertical }
.error { border-left: 3px solid #aa5a40; padding: .55rem .8rem; color: #713e2e; background: #f9eee6; overflow-wrap: anywhere }
#storage-warning { margin: .8rem 0 }
@media (max-width: 850px) {
  .compared { grid-template-columns: 1fr }
  .concept { max-width: 34rem }
  nav label { margin-left: 0 }
}
@media (max-width: 550px) {
  main { padding-inline: .75rem }
  article { padding: .85rem }
  .review { grid-template-columns: 1fr }
  nav label { display: grid; width: 100% }
}
@media print {
  nav, #storage-warning { display: none }
  main { padding: 0 }
  article { break-inside: avoid }
  .strip { min-width: 0 !important }
}
"""

_SCRIPT = """
const prefix = "worldgen.visual-review.v1/" + location.pathname + "/";
const warning = document.querySelector("#storage-warning");
const jump = document.querySelector("#study-jump");
if (jump) jump.addEventListener("change", () => {
  const heading = document.getElementById(jump.value);
  if (heading) { heading.focus(); heading.scrollIntoView(); }
});
for (const form of document.querySelectorAll(".review")) {
  const key = prefix + form.dataset.entry;
  const verdict = form.querySelector("select"), note = form.querySelector("textarea");
  let saved;
  try { saved = JSON.parse(localStorage.getItem(key)); }
  catch { warning.hidden = false; }
  if (saved && typeof saved === "object") {
    if ([...verdict.options].some(o => o.value === saved.verdict)) verdict.value = saved.verdict;
    if (typeof saved.note === "string") note.value = saved.note.slice(0, note.maxLength);
  }
  const remember = () => {
    try {
      if (verdict.value || note.value) localStorage.setItem(key, JSON.stringify({verdict: verdict.value, note: note.value}));
      else localStorage.removeItem(key);
    } catch { warning.hidden = false; }
  };
  verdict.addEventListener("change", remember);
  note.addEventListener("input", remember);
}
"""


def _digest(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _copy_concept(directory, source, panel, digests):
    source = Path(source).resolve()
    if source not in digests:
        digests[source] = _digest(source)
    key = digests[source]
    if panel is not None and (type(panel) is not int or panel not in range(4)):
        raise ValueError(f"Unknown concept quadrant {panel!r}")
    relative = Path("concepts") / f"{key}{'' if panel is None else '-' + str(panel)}.webp"
    target = directory / relative
    target.parent.mkdir(exist_ok=True)
    if panel is None:
        if source != target.resolve():
            shutil.copyfile(source, target)
    else:
        with Image.open(source) as image:
            w, h = image.size
            x, y = panel % 2, panel // 2
            box = (w * x // 2, h * y // 2, w * (x + 1) // 2, h * (y + 1) // 2)
            image.crop(box).save(target, "WEBP", lossless=True, method=3,
                                 icc_profile=image.info.get("icc_profile", b""))
    return relative.as_posix()


def _text(value):
    return escape(str(value if value is not None else ""))


def _image(path, alt):
    url = escape(quote(path, safe="/"))
    return f'<a href="{url}"><img src="{url}" alt="{_text(alt)}" loading="lazy"></a>'


def _metrics(row):
    items = [("View", row.get("view")), ("Grid", f'{row["grid"]} × {row["grid"]}' if row.get("grid") else None)]
    if road := row.get("road"):
        items.append(("Road",road.get("status")))
        if road["length_m"]>0:
            items.extend([("Length",f'{road["length_m"]:.0f} m'),
                          ("Maximum grade",f'{road["max_grade_pct"]:.1f}%'),
                          ("Earth moved",f'{road["moved_m3"]:.1f} m³')])
        if "final_cross_rise_m" in road:
            items.append(("Mean cross-rise over the inner 60% of the road",
                          f'{road["initial_cross_rise_m"]:.2f} → {road["final_cross_rise_m"]:.2f} m'))
    for label, key in (("Setup", "setup_seconds"), ("Replay + readback", "sim_seconds"), ("Render", "render_seconds")):
        seconds = row.get(key)
        if seconds is not None:
            items.append((label, f"{seconds:.3f} s"))
    return '<dl class="metrics">' + "".join(
        f"<div><dt>{_text(label)}</dt><dd>{_text(value)}</dd></div>"
        for label, value in items if value
    ) + "</dl>"


def _published_ratings():
    """The review document binds each signed table row to the pictures and brief it rated."""
    ratings = {}
    source = Path(__file__).with_name("regions") / "RATINGS.md"
    if source.is_file():
        for line in source.read_text(encoding="utf-8").splitlines():
            row, marker, signature = line.partition("<!-- review ")
            if marker and signature.endswith(" -->"):
                cells = [cell.strip() for cell in row.strip().strip("|").split("|")]
                if len(cells) in (3,4):
                    ratings[signature[:-4]] = cells
    return ratings


def _entry(row, number, concept, strip, error, signature, concept_error, rating=None):
    title = row["title"]
    heading = f"study-{number}"
    target = ""
    if concept:
        caption = "Detail reference" if row["group"] == "tool" else "Target concept"
        target = (f'<figure class="concept"><figcaption>{caption}</figcaption>'
                  + _image(concept, f"View the full target concept for {title}") + "</figure>")
    elif concept_error:
        target = '<p class="error">Target concept unavailable. Check the source painting.</p>'
    visual = ""
    review = ""
    if error:
        visual = f'<p class="error"><strong>Render unavailable.</strong> {_text(error)}</p>'
    elif strip:
        stages = row.get("stages", ())
        n = max(1, len(stages))
        labels = "".join(f'<li><strong>Cycle {_text(s["cycle"])}</strong>{_text(s["label"])}</li>' for s in stages)
        visual = ('<figure><figcaption>Native simulation</figcaption><div class="scroll-strip">'
                  f'<div class="strip" style="--count:{n};min-width:{n * 10}rem">'
                  + _image(strip, f"View all rendered stages of {title} at original size")
                  + f'<ol class="stages">{labels}</ol></div></div></figure>')
        review = f'''<fieldset class="review" aria-labelledby="{heading}" data-entry="{signature}">
            <label>Your verdict<select><option value="">Unreviewed</option><option>Reads clearly</option><option>Needs work</option></select></label>
            <label>Review note<textarea maxlength="600" rows="2"></textarea></label></fieldset>'''
    context = f'<p class="context">{_text(row["context"])}</p>' if row.get("context") else ""
    critique = ""
    if rating:
        previous = f' (previously {_text(rating[1])}/5)' if len(rating)==4 and rating[1]!="—" else ""
        critique = f'<p><strong>Visual review · {_text(rating[-2])}/5{previous}</strong> · {_text(rating[-1])}</p>'
    project = ""
    if row.get("project_file") and not error:
        filename = escape(quote(Path(row["project_file"]).name))
        project = f'<a href="./{filename}" download>Editable studio project (.iwg)</a>'
    return (f'<article><h3 id="{heading}" tabindex="-1">{_text(title)}</h3>'
            f'<p class="prompt">{_text(row.get("prompt"))}</p>{context}{_metrics(row)}'
            f'<div class="visuals{" compared" if target else ""}">{target}{visual}</div>{critique}{project}{review}</article>')


def write_review(directory, rows):
    """Write an offline review alongside relative WebP strips and return the index path."""
    directory = Path(directory).resolve()
    directory.mkdir(parents=True, exist_ok=True)
    groups = {"tool": "Tool studies", "region": "Regional studies"}
    sections = {group: [] for group in groups}
    options, digests = [], {}
    ratings = _published_ratings()
    for number, row in enumerate(rows):
        group = row["group"]
        if group not in groups:
            raise ValueError(f"Unknown visual study group {group!r}")
        concept = None
        concept_error = False
        if row.get("concept"):
            try:
                concept = _copy_concept(directory, row["concept"], row.get("panel"), digests)
            except (FileNotFoundError, Image.UnidentifiedImageError):
                concept_error = True
        strip, signature = "", ""
        error = row.get("error")
        if not error:
            relative = Path(row["strip"]) if row.get("strip") else None
            if relative is None:
                error = "No stage image was supplied."
            elif relative.is_absolute() or not (directory / relative).resolve().is_relative_to(directory):
                raise ValueError("Stage images must be inside the report directory")
            elif not (directory / relative).is_file():
                error = f"Stage image {relative.name} is missing."
            else:
                strip, signature = relative.as_posix(), _digest(directory / relative)
        fields = {k: row.get(k) for k in ("id", "group", "title", "prompt", "context", "stages", "grid", "view")}
        # Scope the review to this study's visible content, independent of
        # timings, output filenames, adjacent concept panels and other studies.
        concept_digest = _digest(directory / concept) if concept else None
        content_key = json.dumps([fields, signature, concept_digest, concept_error, str(error or "")], sort_keys=True)
        entry_key = hashlib.sha256(content_key.encode()).hexdigest()
        options.append((group, f'<option value="study-{number}">{_text(row["title"])}</option>'))
        sections[group].append(_entry(row, number, concept, strip, error, entry_key, concept_error,
                                      ratings.get(entry_key)))

    nav = " ".join(f'<a href="#{g}">{label} ({len(sections[g])})</a>'
                   for g, label in groups.items() if sections[g])
    jump = "".join(f'<optgroup label="{label}">' + "".join(html for group, html in options if group == g) + "</optgroup>"
                   for g, label in groups.items() if sections[g])
    content = "".join(f'<section><h2 id="{g}">{label}</h2>{"".join(sections[g])}</section>'
                      for g, label in groups.items() if sections[g])
    if jump:
        nav += f'<label>Jump to a study<select id="study-jump"><option value="">Choose a study</option>{jump}</select></label>'
    index = directory / "index.html"
    index.write_text(f'''<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Worldgen visual review</title><style>{_STYLE}</style></head>
<body><main><header><h1>Worldgen visual review</h1>
<p class="intro">Open an image to inspect it at full size. Your browser saves optional verdicts and notes for each study in this report.</p>
<nav aria-label="Studies">{nav}</nav></header>
<p class="error" id="storage-warning" role="status" hidden>This browser could not store your review. Copy any notes you want to keep.</p>
{content or "<p>No studies were supplied.</p>"}</main><script>{_SCRIPT}</script></body></html>''', encoding="utf-8")
    return index
