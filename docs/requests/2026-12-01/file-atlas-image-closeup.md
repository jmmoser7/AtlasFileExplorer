# File Atlas filters and image close-up

User request (1 December 2026): “seems to be a bug with file atlas where the side bar filter goes missing. also if user zooms to to where an immage fills more than 50% of the screen can you have it just load the full resolution for that at that zoom or further? in that mode hide the info bar.”

Scope: native File Atlas, including the shared folder-map painter used by Slate's File Atlas portal. Moderate change; retain the existing dock, navigation, thumbnail tier and asynchronous preview decoder.

Follow-ups in the same request: show document thumbnails for Photoshop, Illustrator and InDesign files; keep thumbnail imagery at every zoom instead of deliberately replacing it with average-color swatches; finish background thumbnail warming for offscreen files even if the user remains zoomed into a few images.

## Observable behavior

- An individual image whose projected image area exceeds half the canvas area requests original-image detail. Exactly half remains an overview. Further zoom and panning retain the close-up presentation; zooming below the boundary restores the ordinary card.
- The threshold uses the ordinary image rectangle before the close-up presentation changes its layout. The visible intersection with the viewport is not the threshold, since panning must not downgrade a close-up.
- The user confirmed that “info bar” means the file details beneath the image. Those details hide in close-up; bottom window readouts remain a separate preference.
- Thumbnail-capable files retain their image at every zoom. Average colors remain temporary fallbacks while a thumbnail is unavailable. The close-up original-image/detail-hiding rule applies to individual images, not folder stacks or document cards.
- Background warming is independent of the current viewport and must not silently discard the rest of a large folder at a queue limit. Warm jobs populate the disk thumbnail cache; full-size originals remain on demand. Local-only preview and thumbnail admission must not hydrate cloud placeholders.
- Adobe support uses saved document previews and the existing PDF renderer; unavailable previews retain the platform fallback. It does not launch Adobe applications or claim to render every native Adobe document.
- The user clarified that the whole side icon disappears, rather than only an open panel closing. Filters must remain recoverable through the registered search command. The shared dock's invisible collapse zones are under investigation; a keyboard recovery fix alone is not evidence that every cause of disappearance is resolved.

## Ownership and protection

- `atlas-shell::folder_map`: one close-up threshold and image presentation, shared by both callers; painted-output tests cover tree and packed views, overview and non-image neighbors.
- `atlas-core::preview`: existing background decoder, source/decode ceilings and cloud guard. No duplicate image decoder.
- File Atlas preview state: bounded texture residency and upload work; stale work from another root must never attach to reused file IDs.
- `atlas-shell::dock`: existing panel-open command used for filter recovery; no separate sidebar implementation.

## Verification

In progress. Automated rendering, actual window inspection and user acceptance are separate evidence stages.

- First regression run: `cargo test --locked -p atlas-shell closeup_tree_and_packed_images_request_originals --lib` failed against the original paint calls, as expected: the close-up tree card requested no original (`[]`, expected `[0]`). Build 4m02s; test 0.01s. Receipt: `target/file-atlas-closeup-before.log`.
- Before Adobe routing: `cargo test --locked -p atlas-core --release --test thumb_bench -- --ignored --nocapture` passed, 12/12 for each measured extractor. Build 4m46s; test 10.17s. Full decode 157.1ms/file, Windows shell 71.4ms, scaled JPEG 79.6ms, embedded preview 1.44ms. Receipt: `target/file-atlas-adobe-thumb-before.log`.
- The existing `target/debug` and `target/release` caches/profiles are reused. C: had approximately 92GB free before builds and 89.5GB after the baseline dependency build; budget 10GB incremental growth. No source/cache cleanup or build-configuration changes.
- Dock replay before the fix: four neighbors passed and two required guarantees failed—an ordinary click beside the left dock hid the whole bar, and an explicit recovery before first paint lost to saved collapse state. `target/file-atlas-dock-before.log` retains the failures.
- Image replay after close-up implementation but before removing color LOD: five cases passed, and the new all-zoom check reproduced a ready PNG becoming a swatch at LOD 0. `target/file-atlas-closeup-lod-before.log` retains the failure.
- The first combined `--locked` attempt correctly refused the two new, already-version-locked dependency references. Offline Cargo resolution then added only `base64 0.22.1` and `roxmltree 0.21.1` to atlas-core's dependency list, plus canonical ordering/unambiguous-name normalization. No package versions changed; the already-dirty lockfile was preserved (`target/file-atlas-lock-before-resolution.lock`).
- Original decoder checks: 3 passed, including portrait EXIF orientation. Queue admission checks: 3 passed, covering ordinary and explicit prewarm capacity. Receipts: `target/file-atlas-original-decoder-tests.log`, `target/file-atlas-warm-admission-tests.log`.
- Initial Adobe parser run: 8 passed; one raw-thumbnail test exposed unwanted upscaling of a tiny saved preview. Receipt: `target/file-atlas-adobe-tests.log`. The corrected run is recorded below.

### Corrected automated results

- Adobe: all 9 tests passed after preventing raw-preview upscaling, including exact pixels, native dimensions, bounded decoding and malformed metadata (`target/file-atlas-adobe-tests-after.log`).
- File Atlas: 81 passed, 1 benchmark ignored; includes real 24-file offscreen warming with a stationary close-up camera, the 4,193-job backlog model, original-preview cache/lifecycle tests, full Filters recovery, ordinary hidden-preference preservation, tab switches and input regressions (`target/file-atlas-app-tests-after.log`).
- Shared shell: 469 passed, 8 ignored, including actual painted thumbnails at every LOD, close-up metadata hiding/restoration, full image aspect/UVs, all neighboring dock click zones, explicit blister behavior and first-paint recovery (`target/file-atlas-shared-tests-after.log`).
- The after-change release benchmark passed: full decode 157.2ms/file, shell 69.4ms, scaled JPEG 73.8ms and embedded preview 1.56ms (12/12 in every measured extractor). Compared with the before-run, throughput remains broadly comparable; this single same-machine run is not a general performance guarantee.
- The full extraction probe returned real, cacheable image pixels for the generated fixtures: PNG 192×96, flattened PSD 128×64, and PDF-compatible AI 192×96; the latter two replaced 192×192 shell icons. Both fixtures were generated for this test; they are not supplied client documents. Receipt: `target/file-atlas-thumbnail-after.log`.
- Native window inspection passed for the states below. Both `cargo check --locked -p slate --lib` and `cargo check --locked -p slate --lib --tests` passed (1m33s and 1m25s). Existing unrelated unused-code/variable warnings remain. Slate's portal was type-checked, including its test target; its native window was not exercised in this request.

### Native interactive verification

Evaluator: Codex, 1 December 2026. Normal File Atlas entry through `scripts/run-both-dev.ps1 -App native-file-atlas`, with the generated fixture folder as its command-line root. Helper build: 57.57s; File Atlas build: 26.79s; launched app scanned all three files and warmed their thumbnail cache.

Tested executable: `target/debug/native-file-atlas.exe`, version 1.0.7, last write `2026-12-01T22:19:40.3269275Z`, SHA256 `21A9BECF97C9377F527E34832BFDB43F64064E930B77892DB0CF8E68F671B8BC`. Computer Use selected its actual returned File Atlas window (ID 2626144). No installed application or shortcut was replaced.

- At the ordinary overview, PNG, flattened PSD and PDF-compatible AI all displayed their picture previews. A click immediately below the icon stack kept the complete stack visible.
- Ctrl+F opened the full pinned Basic filters dashboard and put keyboard focus in its search field. Typing narrowed to the PNG, and clearing search restored all three files.
- At 242% zoom, file details remained beneath the image. At 1297%, the image covered most of the canvas, its fine checkerboard became clearly resolved, and the file details were absent. At 1840%, image detail and hidden metadata persisted. Returning to 242% restored the file details. The bottom window readouts remained visible throughout, as requested.
- The owned test window was closed after verification; no other application window was closed. User acceptance is not inferred from this evaluator pass.

Unmodified native captures are retained under `target/file-atlas-native-evidence/`: [sharp close-up](../../../target/file-atlas-native-evidence/sharp-closeup.png), [details restored](../../../target/file-atlas-native-evidence/details-restored.png), [filter recovery](../../../target/file-atlas-native-evidence/filters-restored.png), and [Adobe/image overview](../../../target/file-atlas-native-evidence/adobe-and-image-overview.png).

### Adobe compatibility limits and sources

PSD/PSB use saved Photoshop thumbnail resources; AI uses PDF-compatible content or saved XMP thumbnails. INDD support is specifically an accessible XMP JPEG preview or Windows thumbnail provider. Ordinary InDesign binary saved previews are not claimed: no real INDD sample was supplied or verified.

Primary references: [Photoshop file format](https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/), [XMP thumbnails](https://developer.adobe.com/xmp/docs/xmp-namespaces/xmp-data-types/thumbnails/), [Illustrator AI saving](https://helpx.adobe.com/illustrator/desktop/save-and-export/export-files-to-different-formats/save-artwork-in-illustrator-ai-format.html), and [Adobe's conditional INDD XMP preview documentation](https://github.com/AdobeDocs/experience-manager-64.en/blob/main/help/assets/managing-linked-subassets.md).

Original-image requests retain the established decoder ceiling (8,192 pixels on the longest edge, further bounded by GPU capability and cache memory). Slate's File Atlas portal also respects its existing preview enable/resolution preferences. Overview thumbnails and full-size originals remain separate tiers; background warming builds thumbnails for all eligible files, rather than retaining every original in GPU memory.

## Stable release integration

Version 1.0.15 integrates the File Atlas changes on top of published main commit `0ac992732b8efdf0346bcf9007df41f01d4b41d8`. The 1.0.7 executable above was the original interaction check. The release uses the newer alpha-aware thumbnail cache and pinned-panel repaint behavior from main. Adobe paths get a new recipe key so an existing saved shell preview cannot mask the new extractor after upgrade. Other files keep their warmed keys. The existing Windows installer distributes File Atlas and Slate together.
