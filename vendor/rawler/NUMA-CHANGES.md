# rawler, as Numa carries it

This is the `rawler` crate of dnglab's `main` at git `e3f7cded` (1 December
2026, still version 0.8.0), LGPL-2.1 (`LICENSE`), with the changes listed
below. Numa carries it so that its raw decoders can be made faster; every
change keeps the decoded frame bit for bit what upstream produces, checked by
hashing the mosaic of every test raw before and after, except a fix that says
so.

Left out of the crate: `src/bin`, `tests`, `benches`, `examples`, `fuzz`,
`data/testdata`, and the targets and dev-dependencies in `Cargo.toml` that
named them. `Cargo.toml` is written by hand from upstream's, with the
workspace lints spelled out. Nothing else was removed.

## IO-043: from 0.8.0 (`ae01bcb2`) to `main` (`e3f7cded`) (2 December 2026)

557 commits. Numa's changes were put back on top by a three-way merge of
0.8.0 + Numa onto `main`.

**Kept, ported to upstream's code** (bit pumps and Huffman reads now return
errors; LJPEG has restart markers and a decoder per predictor):

- PERF-021 Huffman: the 12-bit cache of one `u32` an entry, generic pumps.
  Filled in runs as upstream now does. Like upstream's, the cache keeps a
  difference in 16 bits.
- PERF-062: the `CODE_ONLY` cache entries.
- PERF-022: `parallel.rs`, CR2 `fields_in_place` (now a `break` into the
  shared end of `raw_image`), NEF `decode_parallel` (wrapping sums like the
  serial loop). The pump keeps `new_zero_padded` and `bit_pos` beside
  upstream's 64-bit refill. A frame with restart markers, subsampling or a
  Huffman table that does not read goes to the single reader, which reports
  the error.
- PERF-027: ORF's `predict` and PPG's selects. Upstream's PPG hue transit now
  divides the second term by 2 (dcraw's formula); the select keeps that.
- PERF-029: Markesteijn tiles of 128 (upstream's tiles now include the
  halo) and the green bounds on all threads.
- PERF-061: `#[inline(always)]` instead of `#[multiversion]` on the Fuji
  sample and block functions.
- PERF-063: `unpack_lines_fn` and the two runs in `decompress_lines`.
- IO-021: `RawSource::new` without `populate`; `subview_padded_or_dummy` and
  `subview_until_eof_padded_or_dummy` in NEF, ORF, RAF and RW2.

**Dropped, upstream does the same now:** PERF-021's `BitPumpMSB` (upstream
`8a5ee0ce` refills 64 bits at a time); IO-008's FX2 entry (`310714a1`, the
same matrices); IO-036 (`rescale` handles any samples per pixel); the black
level deltas (`BlackLevel::with_deltas`, per row and column as the DNG
specification says, instead of their means); the TIFF count guard
(`00c161fa`); IO-021's DNG dummy decode and `file.buf()` in ARW (upstream
passes `dummy` through and uses the buffer).

**The check.** rawler's `decode_file` on 1 272 files (1 228 raws of every make
from raw.pixls.us in `raws-cc0`, the photographer's ten test raws, the
corpus): width, height, samples, an FNV hash of the mosaic, black, white,
white balance, active area and crop. Upstream `main` against `main` with
Numa's changes: **identical on all 1 272**. 0.8.0 with Numa's changes against
`main`, every frame that changes and why:

- 305 RW2 and RWL mosaics: `79e78979`, a Panasonic v4 window that straddles
  the block split took its high byte from the next block (dashes LibRaw does
  not show). Checked by building `main` with that commit undone: those 305
  then hash as before.
- 14 Phase One IIQ and TIF mosaics: the IIQ sensor calibrations
  (`57796795` red-blue flat field, `bd7b5798`, `26c75cf7`, `f832296d`,
  `3b7711ee`).
- 4 Galaxy S23 DNG mosaics: lossless JPEG with restart markers, which 0.8.0
  read as one stream (`5dcaf4c1`, `df22a854`).
- 6 DNG mosaics with a LinearizationTable (Blackmagic ×3, Leica M8, Nikon
  D80, Sigma fp): the table is applied in `apply_scaling` now, after
  OpcodeList1 (`a19ae6b3`); the mosaic holds the stored values. Numa's own
  level paths (proxy, GPU, clipping count) leave such frames to
  `apply_scaling`.
- 8 Super CCD RAFs: kept as a staggered CFA and demosaiced as one
  (`81332e94`), not rotated in the decoder; other dimensions.
- 84 CR3 active areas two pixels larger: IAD1 borders are inclusive
  (`f5e711bf`); 20 of them (R7, R8, R10, R50, R6 II) also a white level of
  14 338 for 12 735, ColorData 48 (`4d41508b`).
- 4 Leaf IIQ active areas from the makernote (`9d901cfb`); the Stylus 1's
  (`954c3677`).
- Black levels: 7 Canon CRW and CR2 by the median of the masked areas
  (`d7390b2b`), the EOS 1000D in 12 bits (`f5e711bf`), Samsung NX500 SRW
  (`144d7bdd`), Sony A200–A390 ARW1 shifted to 12 bits with their white
  (`4cb625cc`); the DC-GH5S's white (`47d2b4bd`).
- White balance: two CR2 multiple exposures to 1, 1, 1 (`ce329049`); the
  EOS-1Ds from its makernote (`d26d8926`).
- 14 files that did not decode do now (new bodies, CHDK CRWs, a short
  Hasselblad strip). None that decoded fails.

Also changed for Numa's renders, not the mosaic: `apply_scaling` divides by
the white level less the largest black level of each plane (it was each 2×2
position's own), clips below black and multiplies by the reciprocal.

## Changes

### PERF-021: bits and codes, faster on one thread (28 September 2026)

- `pumps.rs`: `BitPumpMSB` keeps its bits at the top of a 64-bit word and
  refills eight bytes at a time, where it took one 32-bit chunk through an
  iterator. The same bits in the same order; a refill with nothing left
  still panics. Every decoder that reads a plain most-significant-first
  stream uses it (NEF, ORF, ARW, PEF, SRW, RAF, …).
- `decompressors/ljpeg/huffman.rs`: the decode cache holds one `u32` an entry
  (bits to consume, difference) where an `Option<(u8, i16)>` took six bytes,
  and covers 12 bits rather than 13, so it is 16 KB instead of 48 and stays in
  the first-level cache. A code that reads no bits is left to the slow path,
  which reads it the same way. The decode functions take their pump as a
  generic rather than `dyn`.

Measured, one thread: a 22 MP CR2 99 → 76 ms, 50 MP CR2 240 → 177 ms, 24 MP
NEF 87 → 54 ms, 45 MP NEF 168 → 106 ms, ORF 138 → 134 ms.

### PERF-022: one stream on several threads (28 September 2026)

- `decompressors/ljpeg/parallel.rs` (new): a Huffman-coded stream cut into
  up to four parts, each read from its own first byte on a pool of its own
  (not the global one, whose idle threads spin), the joins found where the
  reading of one part meets a code boundary noted at the start of the next.
  Huffman codes resynchronise within a few codes, and from a boundary both
  readings agree, so the result is exactly the single reader's; a stream
  whose parts do not join is read in one go as before. Also the JPEG
  unstuffing (the zero after each 0xFF) done side by side.
- `decompressors/ljpeg/decompressors.rs`: `decode_ljpeg` takes that path for
  a frame of predictor 1 whose components share one table.
- `decoders/cr2.rs`: a plain raw frame in vertical fields is decoded straight
  into its place in the picture, without the frame in between and the copy
  field by field (`fields_in_place`); the end of `raw_image` moved into
  `finish` so both paths share it. sRAW and the hinted models go as before.
- `decoders/nef.rs`: a lossless NEF with one table throughout takes the same
  path (`decode_parallel`); the dither's random number, a multiply-with-carry
  generator, is advanced to each row's start as a power modulo
  15700 · 2¹⁶ − 1.
- `pumps.rs`: `BitPumpMSB::new_zero_padded` and `bit_pos`;
  `decompressors/ljpeg/huffman.rs`: `HuffTable::same_code`.

Measured, wall / processor time: 22 MP CR2 99/98 → 20/76 ms, 50 MP CR2
239/239 → 53/174 ms, 24 MP NEF 88/87 → 23/85 ms, 45 MP NEF 168/168 → 48/169
ms. The mosaic hashes the same on 502 raws of every make from raw.pixls.us.

### PERF-027: ORF's prediction without branches (28 September 2026)

- `decoders/orf.rs`: the predictor's choice between its three candidates is
  worked out as selects rather than nested branches, which the noise in a
  picture kept mispredicting. The same arithmetic, wrapping where the
  release build always wrapped. (Replacing the loop that finds `nbits` with a
  closed form was tried and was slower.)

Measured, one thread: an E-M1 Mark II ORF 133 → 104 ms. The mosaic hashes the
same on all 23 ORFs from raw.pixls.us and both test frames.
- `imgop/sensor/bayer/ppg.rs`: the same for PPG — the green pass works out
  all four directional candidates and keeps the first with the least
  gradient, `hue_transit` and the red/blue pass work out both and keep one.
  Each candidate is the expression it was.

Measured, four threads: the Bayer demosaic stage of a 22 MP CR2 161 → 135 ms,
of a 45 MP NEF 327 → 277 ms. Decode, proxy and default render hash the same
on the ten test raws.

### PERF-029: Markesteijn in larger tiles (28 September 2026)

- `imgop/sensor/xtrans/markesteijn.rs`: tiles of 128 pixels rather than 64.
  Each tile computes a margin it does not keep; at 64 that was 2.6 times the
  pixels written, at 128 it is 1.5 times. A pixel's value depends only on its
  neighbourhood within the margin, so the output does not change: the whole
  decode, proxy and render hash the same on all 70 RAFs from raw.pixls.us.

Measured on the X-T5, four threads: the demosaic stage 1180 → 970 ms, the
whole decode 7.4 → 6.5 processor-seconds; sixteen threads 634 → 551 ms.
- The same file: `compute_green_bounds` row by row on all threads, where it
  ran over the whole frame on one. Each pixel's bounds are its own
  neighbours'; identical on the 70 RAFs. X-T5, sixteen threads: the demosaic
  stage 546 → 426 ms.

### IO-021: a look at a raw reads what it looks at (28 September 2026)

- `rawsource.rs`: `RawSource::new` maps the file without `populate` and
  without the `WillNeed`/`Sequential` advice, so the kernel reads the pages a
  reader touches instead of the whole file before anything is parsed. A
  decode touches them all and is no slower (explore-build measured it cold:
  5DS 561 → 528 ms, X-T5 944 → 904). The same SIGBUS an mmap always had if
  the file is cut short under it; `populate` never prevented that either.
- `rawsource.rs`: `subview_padded_or_dummy` and
  `subview_until_eof_padded_or_dummy`. Padding a view that ends at the end of
  the file copied all of it — the raw data of a NEF, ORF, RAF or RW2 — even
  for a dummy decode (the geometry only), which reads none of it; a dummy one
  now gets zeros of the same length, allocated but neither read nor written.
  Used by `decoders/nef.rs`, `orf.rs`, `raf.rs` and `rw2.rs` where they took
  the padded views.
- `decoders/dng.rs`: a dummy decode no longer decodes the frame
  (`plain_image_from_ifd`) for its size.
- `decoders/arw.rs`, `decoders/mod.rs`: `file.buf()` where `file.as_vec()`
  copied the whole file into memory to read a few kilobytes of it (the SR2
  private data, the key tables, a file size).

Measured in Numa, each file evicted from the page cache first, on 560
files (every raw.pixls.us make, the ten test raws, the photographer's own):
an embedded preview 44.2 → 2.8 MB read a file, a summary 44.1 → 10.7 MB and
29 → 3.8 ms; per test raw a summary reads 0.3–2.6 MB where it read 17–86.
Every preview and every summary the same (Numa's `ENGINEERING.md`, 28
September); one DNG that failed its full decode now has a summary.

### PERF-061: Fuji's samples without a dispatch each (28 September 2026)

- `decoders/raf/fuji_decompressor.rs`: `read_code` is `#[inline(always)]`
  instead of `#[multiversion]`, and so are the sample and block functions
  above it, down to `decompress_strip`. multiversion gives a function with
  arguments a dispatcher that runs on every call, and the clone it picks is
  a `#[target_feature]` function, which cannot be inlined into its caller:
  every sample of an X-Trans frame paid a call and a dispatch. The LZCNT the
  clone was for bought less than that cost; multiversioning the whole strip
  instead was measured and was slower than plain inlining.

Measured, X-T5, medians of three runs: one core 971 → 890 ms, sixteen
threads 125 → 115 ms wall and 1151 → 1040 processor-ms. The mosaic hashes
the same on all 70 RAFs from raw.pixls.us and the test frame.

### PERF-062: a code's entry in the decode cache when its difference does not fit (28 September 2026)

- `decompressors/ljpeg/huffman.rs`: where a code ends within the cache's
  12 bits but its difference does not, the cache entry now holds the code's
  length, shift and difference length (`CODE_ONLY`), so only the difference
  is left to read. Before, such a code went to the slow path, which peeked
  the table's full width again and looked it up in `hufftable` — 64 K
  entries of three bytes for a 16-bit table, which does not stay in the
  first-level cache. The difference is read by the same `huff_diff` as
  before. The idea is rawspeed's prefix-code decoder (LGPL-2.1, read, not
  copied): a table entry that is either the whole decoded difference or
  the code with the difference still to read.

Measured over the 184 lossless-JPEG and Huffman-coded raws of raw.pixls.us
(CR2, NEF, DNG, PEF, 3FR…), sixteen threads: processor time −2.3 % in all,
−20 to −34 % on the frames whose differences are long — older Canon CR2s,
lossless NEFs from the D3/D3S/D4S/D300S, Leica M DNGs; the 5D Mark III one
core 71.7 → 70.4 ms. The mosaic hashes the same on all 528 raws.

### PERF-063: uncompressed frames unpacked in two runs, not a task per row (28 September 2026)

- `decompressors/mod.rs`: `unpack_lines_fn` (new), and `decompress_lines`,
  split the frame into two runs of rows where they made a rayon task of
  every row; `decompressors/packed.rs` unpacks with it. Unpacking is moving
  memory: on sixteen threads a task per row was no faster than one thread
  and cost seven times the processor time. The idea is rawspeed's, which
  copies an uncompressed frame on one thread (read, not copied). The
  decoders that do real work per row (ARW2, RW2, NEF, IIQ) keep
  `decompress_lines_fn`.

Measured, a 42 MP uncompressed ARW (A7R3), sixteen threads: 10.8 ms and 78
processor-ms → 8.8 ms and 12.3; one run was 10.4 / 10.3, four 8.4 / 18.
Over the 123 uncompressed and 16-bit raws of raw.pixls.us: processor time
−24 %, wall time within the noise; an uncompressed X-H2S RAF 52 → 6
processor-ms. The mosaic hashes the same on all 528 raws.

### IO-008: the Sony ILME-FX2 (29 September 2026)

- `data/cameras/sony/fx2.toml` (new): the body, which 0.8.0 and dnglab's
  `main` (still `ae01bcb2` that day) do not know, so its ARWs failed as an
  unknown camera. Nobody has published a matrix of the FX2's own; it has
  the 33 MP sensor of the ILCE-7M4 and ILCE-7CM2, and the entry takes both
  matrices of rawler's own `a7cm2.toml` (Adobe DNG Converter's). Its D65 is
  the one LibRaw's `adobe_coeff` (`src/tables/colordata.cpp`) and rawspeed's
  `cameras.xml` give the ILME-FX2: 7460 −2365 −588 / −5687 13442 2474 /
  −624 1156 6584. Levels and crop come from the file, as for the 7M4.
  (rawler's `a7m4.toml` carries the ILCE-7M3's D65 instead of that one;
  left as it is, like every body already known.)

Checked: the four FX2 frames of raw.pixls.us (8807–8810: uncompressed,
compressed, lossless and lossless medium) decode, make their proxies and
render; the renders of fifteen frames of bodies it knew (the ten test raws,
two 7M4s, a 7CM2, an FX3 and an FX30) hash as before.

### IO-036: a monochrome DNG is scaled (19 October 2026)

- `rawimage.rs`: `apply_scaling` on a `BlackIsZero` frame of one sample a
  photosite — a monochrome sensor's DNG (Leica Monochrom, Pentax K-3 III
  Monochrome) — scales it as a mosaic is scaled, the black level repeating
  the same way, where it reached a `todo!()` and panicked. A frame of more
  samples still does. No other frame takes the new arm, so every frame that
  decoded before decodes as before.

Checked: the K-3 III Monochrome's DNG of raw.pixls.us (7081) develops, grey
and cropped as its PEF (7082) does (`raw::tests::a_monochrome_sensor_develops_to_grey`).

### DNG: the black in BlackLevelDeltaH and BlackLevelDeltaV (8 November 2026)

- `decoders/dng.rs`: `get_blacklevels` adds the mean of `BlackLevelDeltaH`
  and the mean of `BlackLevelDeltaV` to every black level, as dcraw, LibRaw
  and RawTherapee do. A file with deltas and no `BlackLevel` gets the deltas
  alone. Adobe DNG Converter writes some Canon raws (EOS 5D, 20D, 30D, 40D,
  Rebel XSi, 1D Mark II) with `BlackLevel` 0 and all of their black, about
  128 of 4095, in `BlackLevelDeltaV`. 0.8.0 read only `BlackLevel`, so no
  black came off, and the white balance turned the rest magenta.
- This fix changes the frame of such a DNG on purpose. A DNG without deltas
  decodes as before. Upstream rawler now applies each row and column
  (`BlackLevel::with_deltas`); take that at the next sync.

Checked: 295 MIT-Adobe FiveK DNGs against their own embedded preview, median
a* +10.25 before and +0.05 after; every Canon body within 0.8, the Nikon and
Leica bodies unchanged. The corpus fingerprints hold.

### IO-042: a white level at or below black (3 December 2026)

- `rawimage.rs`: `RawImage::guard_white_level`, called by `apply_scaling`
  and by the render's `RescaleMosaic` step (`imgop/render/exec.rs`). For
  integer data a white level at or below the largest black level becomes
  the full range of the bits per sample (16 bits without them), with a
  warning, as darktable does; upstream's `rescale` returned an error and the
  frame did not develop. A frame whose white is above black is untouched.

Checked: `rawimage::tests::white_at_or_below_black_takes_the_full_range`.

### A CR3 without its GPS box (4 December 2026)

- `formats/bmff/ext_cr3/cr3desc.rs`: `Cr3DescBox::cmt4` is an `Option`; a
  missing CMT4 is no longer "corrupt file?". `decoders/cr3.rs` reads the GPS
  tags, the GPS directory and its makernote blob only where the box is.
  exiftool's `-gps:all=` removes CMT4 from a CR3, as photographers do before
  sharing; upstream then found no make or model and the frame did not open.

Checked: `tests/corpus.rs` `a_cr3_without_its_gps_box_still_decodes` (the R6
frame with its CMT4 made a `free` box), and an EOS R5 APS-C frame stripped by
exiftool.

### Fuzzing: an image size has a ceiling (DEV-020, 15 December 2026)

- `decoders/mod.rs`: `image_bytes` (39 callers, among them the TIFF strip
  and tile readers) and `within_ceiling`, which `alloc_image_ok!` and
  `alloc_image_typed_ok!` in `pixarray.rs` now call first (27 callers), refuse
  a frame over `MAX_IMAGE_BYTES` (8 GiB; 512 MiB when built with
  `--cfg fuzzing`). A DNG whose thumbnail IFD claims a huge strip image made
  `decode_strips` allocate 21 GB: an abort, which no `catch_unwind` stops.
  8 GiB still holds a 400 MP three-sample DNG at 32 bits a sample. The three
  `alloc_image_plain!` calls (RAF dummy frames, CR2 LJPEG) are not checked.
  Upstreamable.
- `Cargo.toml`: `cfg(fuzzing)` is a known cfg.

Checked: `crates/numa-io/tests/fuzz_crashes.rs`
`a_forged_thumbnail_size_is_an_error`, on the input that asked for 21 GB.

### Fuzzing: RADC sizes and multipliers (DEV-020, 15 December 2026)

- `decompressors/radc.rs` (Kodak DC50 KDC, Apple QuickTake 150):
  `decompress` refuses a width over 768, an odd width or a height that is not
  a multiple of four, which indexed past its 386-entry line buffers (a panic:
  "index out of bounds: the len is 386 but the index is 32384"), and a
  multiplier of 0, which it divides by. dcraw has the same limits. 737 bytes
  reach it (`fuzz-crashes/rawler/radc-past-line-buffer`). Upstreamable.

Checked: `crates/numa-io/tests/fuzz_crashes.rs` (it panicked before).

### Fuzzing: an X3F's metadata is an error (DEV-020, 15 December 2026)

- `decoders/x3f.rs`: `raw_metadata` returns an error instead of `todo!()`.
  Twelve bytes that start `FOVb` panicked every caller; Numa caught it
  where it reads metadata. Upstreamable.
