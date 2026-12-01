//! Cancellation of the CD/DVD extract functions (`*_cancellable`).
//!
//! Two properties per function: a `cancel` that trips part-way stops the
//! extract early with `ChdError::Cancelled` and leaves no output files; a
//! `cancel` that never trips produces exactly the bytes the
//! non-cancellable function does.

use std::cell::Cell;
use std::path::Path;

use libchdman_rs::cd::{self, CdCreateOptions};
use libchdman_rs::dvd::{self, DvdCreateOptions};
use libchdman_rs::ChdError;

mod common;

/// Progress calls to allow before `cancel` starts returning true. Small
/// enough that every fixture has plenty of sectors left after it.
const CANCEL_AFTER: u32 = 10;

fn tmpdir() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

fn cd_chd_from_cue(dir: &Path) -> std::path::PathBuf {
    let _ = common::fixtures_dir();
    let chd = dir.join("cd.chd");
    cd::create_from_cue(
        &common::fixture_path(common::assets::CD_CUE),
        &chd,
        CdCreateOptions::default(),
        &mut |_| {},
        &|| false,
    )
    .unwrap();
    chd
}

fn cd_chd_from_iso(dir: &Path) -> std::path::PathBuf {
    let _ = common::fixtures_dir();
    let chd = dir.join("cd_iso.chd");
    cd::create_from_iso(
        &common::fixture_path(common::assets::CD_ISO),
        &chd,
        CdCreateOptions::default(),
        &mut |_| {},
        &|| false,
    )
    .unwrap();
    chd
}

fn dvd_chd(dir: &Path) -> std::path::PathBuf {
    let _ = common::fixtures_dir();
    let chd = dir.join("dvd.chd");
    dvd::create_from_iso(
        &common::fixture_path(common::assets::DVD_ISO),
        &chd,
        DvdCreateOptions::default(),
        &mut |_| {},
        &|| false,
    )
    .unwrap();
    chd
}

/// Names of everything in `dir` except the source CHDs.
fn outputs_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| !n.ends_with(".chd"))
        .collect();
    v.sort();
    v
}

/// Run `f` with a progress/cancel pair where cancel trips once progress
/// has been called `CANCEL_AFTER` times. Returns the result, the number
/// of progress calls, and the last progress value.
fn run_with_cancel(
    f: impl FnOnce(&mut dyn FnMut(u64), &dyn Fn() -> bool) -> libchdman_rs::Result<()>,
) -> (libchdman_rs::Result<()>, u32, u64) {
    let calls = Cell::new(0u32);
    let last = Cell::new(0u64);
    let result = f(
        &mut |b| {
            calls.set(calls.get() + 1);
            last.set(b);
        },
        &|| calls.get() >= CANCEL_AFTER,
    );
    (result, calls.get(), last.get())
}

#[test]
fn cd_extract_to_cue_cancel_stops_and_cleans_up() {
    let dir = tmpdir();
    let chd = cd_chd_from_cue(dir.path());
    let cue = dir.path().join("out.cue");
    let bin = dir.path().join("out.bin");
    let total = (43 + 225) * 2352u64;

    let (res, calls, last) =
        run_with_cancel(|p, c| cd::extract_to_cue_cancellable(&chd, &cue, &bin, p, c));
    assert!(matches!(res, Err(ChdError::Cancelled)), "{res:?}");
    assert!((CANCEL_AFTER..=64).contains(&calls), "calls = {calls}");
    assert!(last < total, "extract ran to the end");
    assert_eq!(outputs_in(dir.path()), Vec::<String>::new());
}

#[test]
fn cd_extract_to_iso_cancel_stops_and_cleans_up() {
    let dir = tmpdir();
    let chd = cd_chd_from_iso(dir.path());
    let iso = dir.path().join("out.iso");

    let (res, calls, _) = run_with_cancel(|p, c| cd::extract_to_iso_cancellable(&chd, &iso, p, c));
    assert!(matches!(res, Err(ChdError::Cancelled)), "{res:?}");
    assert!((CANCEL_AFTER..=64).contains(&calls), "calls = {calls}");
    assert_eq!(outputs_in(dir.path()), Vec::<String>::new());
}

#[test]
fn cd_extract_to_gdi_cancel_stops_and_cleans_up() {
    let dir = tmpdir();
    let chd = cd_chd_from_cue(dir.path());
    let gdi = dir.path().join("out.gdi");

    let (res, calls, _) = run_with_cancel(|p, c| cd::extract_to_gdi_cancellable(&chd, &gdi, p, c));
    assert!(matches!(res, Err(ChdError::Cancelled)), "{res:?}");
    assert!((CANCEL_AFTER..=64).contains(&calls), "calls = {calls}");
    assert_eq!(outputs_in(dir.path()), Vec::<String>::new());
}

#[test]
fn cd_extract_to_gdi_cancel_in_second_track_removes_both_track_files() {
    // The data track is 43 frames, so tripping after 50 progress calls
    // lands in track 02: track 01's finished file must go too.
    let dir = tmpdir();
    let chd = cd_chd_from_cue(dir.path());
    let gdi = dir.path().join("out.gdi");
    let calls = Cell::new(0u32);
    let res =
        cd::extract_to_gdi_cancellable(&chd, &gdi, &mut |_| calls.set(calls.get() + 1), &|| {
            calls.get() >= 50
        });
    assert!(matches!(res, Err(ChdError::Cancelled)), "{res:?}");
    assert!((44..43 + 225).contains(&calls.get()));
    assert_eq!(outputs_in(dir.path()), Vec::<String>::new());
}

#[test]
fn dvd_extract_to_iso_cancel_stops_and_cleans_up() {
    let dir = tmpdir();
    let chd = dvd_chd(dir.path());
    let iso = dir.path().join("out.iso");
    let total = std::fs::metadata(common::fixture_path(common::assets::DVD_ISO))
        .unwrap()
        .len();

    let (res, calls, last) =
        run_with_cancel(|p, c| dvd::extract_to_iso_cancellable(&chd, &iso, p, c));
    assert!(matches!(res, Err(ChdError::Cancelled)), "{res:?}");
    assert!(calls >= CANCEL_AFTER, "calls = {calls}");
    assert!(last <= 64 * 2048 * 2, "last = {last}");
    assert!(last < total);
    assert_eq!(outputs_in(dir.path()), Vec::<String>::new());
}

#[test]
fn dvd_extract_to_writer_cancel_returns_cancelled() {
    let dir = tmpdir();
    let chd = dvd_chd(dir.path());
    let mut buf = Vec::new();
    let (res, _, last) =
        run_with_cancel(|p, c| dvd::extract_to_writer_cancellable(&chd, &mut buf, p, c));
    assert!(matches!(res, Err(ChdError::Cancelled)), "{res:?}");
    // The writer keeps what it was given; cleanup is the caller's.
    assert_eq!(buf.len() as u64, last);
}

#[test]
fn cancel_before_start_leaves_no_files() {
    let dir = tmpdir();
    let cd_chd = cd_chd_from_cue(dir.path());
    let dvd = dvd_chd(dir.path());
    let yes = || true;
    let res = cd::extract_to_cue_cancellable(
        &cd_chd,
        &dir.path().join("a.cue"),
        &dir.path().join("a.bin"),
        &mut |_| panic!("no sector should be written"),
        &yes,
    );
    assert!(matches!(res, Err(ChdError::Cancelled)));
    let res = dvd::extract_to_iso_cancellable(
        &dvd,
        &dir.path().join("b.iso"),
        &mut |_| panic!("no sector should be written"),
        &yes,
    );
    assert!(matches!(res, Err(ChdError::Cancelled)));
    assert_eq!(outputs_in(dir.path()), Vec::<String>::new());
}

#[test]
fn errors_after_create_remove_the_output() {
    // dvd::extract_to_iso creates the ISO before it opens the CHD, so a
    // CD CHD is rejected only after the file exists. It must not remain.
    let dir = tmpdir();
    let chd = cd_chd_from_cue(dir.path());
    let res =
        dvd::extract_to_iso_cancellable(&chd, &dir.path().join("x.iso"), &mut |_| {}, &|| false);
    assert!(matches!(res, Err(ChdError::UnsupportedFormat)), "{res:?}");
    assert_eq!(outputs_in(dir.path()), Vec::<String>::new());
}

#[test]
fn cd_cue_never_cancelled_matches_old_function() {
    let dir = tmpdir();
    let chd = cd_chd_from_cue(dir.path());
    let (old_cue, old_bin) = (dir.path().join("old.cue"), dir.path().join("old.bin"));
    let (new_cue, new_bin) = (dir.path().join("new.cue"), dir.path().join("new.bin"));
    cd::extract_to_cue(&chd, &old_cue, &old_bin, &mut |_| {}).unwrap();
    let mut last = 0;
    cd::extract_to_cue_cancellable(&chd, &new_cue, &new_bin, &mut |b| last = b, &|| false).unwrap();
    assert_eq!(
        std::fs::read(&old_bin).unwrap(),
        std::fs::read(&new_bin).unwrap()
    );
    assert_eq!(last, std::fs::metadata(&new_bin).unwrap().len());
    // The CUE names its own BIN; otherwise identical.
    let old_text = std::fs::read_to_string(&old_cue).unwrap();
    let new_text = std::fs::read_to_string(&new_cue).unwrap();
    assert_eq!(old_text.replace("old.bin", "new.bin"), new_text);
}

#[test]
fn cd_iso_never_cancelled_matches_old_function() {
    let dir = tmpdir();
    let chd = cd_chd_from_iso(dir.path());
    let (old, new) = (dir.path().join("old.iso"), dir.path().join("new.iso"));
    cd::extract_to_iso(&chd, &old, &mut |_| {}).unwrap();
    cd::extract_to_iso_cancellable(&chd, &new, &mut |_| {}, &|| false).unwrap();
    let new_bytes = std::fs::read(&new).unwrap();
    assert_eq!(std::fs::read(&old).unwrap(), new_bytes);
    assert_eq!(
        new_bytes,
        std::fs::read(common::fixture_path(common::assets::CD_ISO)).unwrap()
    );
}

#[test]
fn cd_gdi_never_cancelled_matches_old_function() {
    let dir = tmpdir();
    let chd = cd_chd_from_cue(dir.path());
    let old_dir = dir.path().join("old");
    let new_dir = dir.path().join("new");
    std::fs::create_dir(&old_dir).unwrap();
    std::fs::create_dir(&new_dir).unwrap();
    cd::extract_to_gdi(&chd, &old_dir.join("disc.gdi"), &mut |_| {}).unwrap();
    cd::extract_to_gdi_cancellable(&chd, &new_dir.join("disc.gdi"), &mut |_| {}, &|| false)
        .unwrap();
    let names = outputs_in(&old_dir);
    assert_eq!(names, outputs_in(&new_dir));
    assert_eq!(names.len(), 3, "{names:?}");
    for n in names {
        assert_eq!(
            std::fs::read(old_dir.join(&n)).unwrap(),
            std::fs::read(new_dir.join(&n)).unwrap(),
            "{n} differs"
        );
    }
}

#[test]
fn dvd_iso_never_cancelled_matches_old_function() {
    let dir = tmpdir();
    let chd = dvd_chd(dir.path());
    let (old, new) = (dir.path().join("old.iso"), dir.path().join("new.iso"));
    dvd::extract_to_iso(&chd, &old, &mut |_| {}).unwrap();
    dvd::extract_to_iso_cancellable(&chd, &new, &mut |_| {}, &|| false).unwrap();
    let new_bytes = std::fs::read(&new).unwrap();
    assert_eq!(std::fs::read(&old).unwrap(), new_bytes);
    assert_eq!(
        new_bytes,
        std::fs::read(common::fixture_path(common::assets::DVD_ISO)).unwrap()
    );
}
