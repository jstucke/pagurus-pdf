//! `cargo xtask release`: builds the AppImage, the tarball and the AppImage runtime's source
//! download (ADR 0006) in `target/release-dist/`, and
//! `cargo xtask notices`: the third-party license notices on their own (the license check).
//!
//! The binary is built in an Ubuntu 22.04 container (podman), so it runs with glibc 2.35 and
//! newer, or on the host with `--native`. Both downloads are made from the same staged tree
//! ([`stage`]) with the binary stripped ([`strip`]: its symbols stay in `target/release-dist/`);
//! the packaging files it takes are in `packaging/`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The app id: the desktop entry's and metainfo's file names, and the icon name.
pub const APP_ID: &str = "io.github.jstucke.PagurusPDF";

/// The target `--target` defaults to.
pub const DEFAULT_TARGET: &str = "x86_64-unknown-linux-gnu";
/// The container the release is built in: its glibc ([`GLIBC_FLOOR`]) is the oldest the release
/// runs on.
const CONTAINER_IMAGE: &str = "docker.io/library/ubuntu:22.04";
/// Ubuntu 22.04's glibc, the newest a container build may need.
const GLIBC_FLOOR: [u32; 2] = [2, 35];

/// appimagetool (runs on the host) and the AppImage runtime it puts in front of the image (one
/// for the target), pinned releases checked against their SHA-256.
const APPIMAGETOOL_VERSION: &str = "1.9.1";
const RUNTIME_VERSION: &str = "20251108";

/// The SHA-256 of appimagetool [`APPIMAGETOOL_VERSION`] for a host of `arch`.
fn appimagetool_sha256(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"),
        "aarch64" => Some("f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158"),
        _ => None,
    }
}

/// The SHA-256 of the AppImage runtime [`RUNTIME_VERSION`] for `arch`.
fn runtime_sha256(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"),
        "aarch64" => Some("00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444"),
        _ => None,
    }
}

/// A pinned source archive: its file name (downloaded and shipped as), where it's from, and its
/// SHA-256.
struct SourceArchive {
    file: &'static str,
    url: &'static str,
    sha256: &'static str,
}

/// What the runtime [`RUNTIME_VERSION`] was built from, for its source download (ADR 0006): the
/// runtime (GitHub's archive of the tag), libfuse (LGPL-2.1, linked in statically) and
/// squashfuse, which calls it, at the versions and SHA-256 the runtime's
/// `scripts/common/install-dependencies.sh` pins. With the runtime, these change together.
const RUNTIME_SOURCES: [SourceArchive; 3] = [
    SourceArchive {
        file: "type2-runtime-20251108.tar.gz",
        url: "https://github.com/AppImage/type2-runtime/archive/refs/tags/20251108.tar.gz",
        sha256: "4c4f6df4647c9f01f871d7edd3716d8aeeffda9d22ffbebe3fccd95a6ab52c95",
    },
    SourceArchive {
        file: "fuse-3.15.0.tar.xz",
        url: "https://github.com/libfuse/libfuse/releases/download/fuse-3.15.0/fuse-3.15.0.tar.xz",
        sha256: "70589cfd5e1cff7ccd6ac91c86c01be340b227285c5e200baa284e401eea2ca0",
    },
    SourceArchive {
        file: "squashfuse-0.5.2.tar.gz",
        url: "https://github.com/vasi/squashfuse/archive/0.5.2.tar.gz",
        sha256: "db0238c5981dabbd80ee09ae15387f390091668ca060a7bc38047912491443d3",
    },
];

/// `cargo xtask release [--native] [--target T]`.
pub fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let mut native = false;
    let mut target = DEFAULT_TARGET.to_string();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--native" => native = true,
            "--target" => target = args.next().ok_or("--target needs a target triple")?.to_string(),
            _ => return Err(format!("release: unknown argument {arg}")),
        }
    }
    let arch = target.split('-').next().unwrap_or_default().to_string();
    let version = package_version(root)?;
    let dist = root.join("target/release-dist");
    let work = dist.join("work");
    let name = format!("pagurus-pdf-{version}-{arch}");
    let appimage_name = format!("Pagurus_PDF-{version}-{arch}.AppImage");
    let tarball_name = format!("{name}.tar.gz");
    let source_name = format!("appimage-runtime-{RUNTIME_VERSION}-source");
    let source_tar_name = format!("{source_name}.tar");
    // The binary's symbols, for turning a user's backtrace into function names: attached to the
    // release, not in the AppImage or the tarball.
    let symbols_name = format!("{name}.debug");
    // The files are made in `work/` and moved into `dist` once every check passed, so a failed
    // run leaves neither an unchecked file nor one from an earlier run.
    remove_if_present(&work)?;
    for file in [&appimage_name, &tarball_name, &source_tar_name, &symbols_name] {
        remove_if_present(&dist.join(file))?;
    }
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;

    // What's quick and can fail comes before the long build.
    step("third-party notices");
    let notices = work.join("THIRD-PARTY-LICENSES.html");
    write_notices(root, &target, &notices)?;
    step("appimagetool");
    let (appimagetool, runtime) = appimage_tools(root, &arch)?;
    let sources = RUNTIME_SOURCES
        .iter()
        .map(|s| fetch(s.url, &root.join("target/appimage-tools").join(s.file), s.sha256, 0o644))
        .collect::<Result<Vec<_>, _>>()?;

    let binary = if native {
        step(&format!("building on the host for {target}"));
        build_native(root, &target)?
    } else {
        step(&format!("building in {CONTAINER_IMAGE} for {target}"));
        build_in_container(root, &target)?
    };
    step("checking the binary");
    check_binary(&binary, if native { None } else { Some(GLIBC_FLOOR) })?;
    let stripped = work.join("pagurus-pdf");
    let symbols = work.join(&symbols_name);
    strip(&binary, &stripped, &symbols)?;
    let inputs = Inputs { binary: &stripped, notices: &notices };

    step("AppImage");
    let appdir = work.join("AppDir");
    stage_appdir(root, &inputs, &appdir)?;
    validate_metadata(&appdir.join("usr"))?;
    let appimage = work.join(&appimage_name);
    pack_appimage(&appdir, &appimagetool, &runtime, &arch, &appimage)?;
    smoke_test(root, &appimage, &arch, &work)?;

    step("tarball");
    tarball_tree(root, &inputs, &work.join(&name))?;
    let tarball = work.join(&tarball_name);
    tar(&work, &name, "-czf", &tarball)?;

    step("AppImage runtime source");
    runtime_source_tree(root, &sources, &work.join(&source_name))?;
    let source_tar = work.join(&source_tar_name);
    tar(&work, &source_name, "-cf", &source_tar)?;

    println!();
    for (file, name) in [
        (&appimage, &appimage_name),
        (&tarball, &tarball_name),
        (&source_tar, &source_tar_name),
        (&symbols, &symbols_name),
    ] {
        let to = dist.join(name);
        std::fs::rename(file, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        println!("{}", to.display());
    }
    Ok(())
}

/// `cargo xtask notices [FILE]`: writes the notices (default `target/THIRD-PARTY-LICENSES.html`),
/// failing when a dependency's license isn't accepted in `packaging/about.toml`.
pub fn notices(root: &Path, args: &[&str]) -> Result<(), String> {
    let out = match args {
        [] => root.join("target/THIRD-PARTY-LICENSES.html"),
        [file] => std::env::current_dir().map_err(|e| e.to_string())?.join(file),
        _ => return Err("usage: cargo xtask notices [FILE]".into()),
    };
    write_notices(root, DEFAULT_TARGET, &out)?;
    println!("{}", out.display());
    Ok(())
}

/// Prints the step the release is at.
fn step(what: &str) {
    println!("==> {what}");
}

/// The app's version, from `viewer/Cargo.toml`.
fn package_version(root: &Path) -> Result<String, String> {
    let path = root.join("viewer/Cargo.toml");
    let manifest = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    manifest
        .lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
        .map(String::from)
        .ok_or_else(|| format!("{}: no version", path.display()))
}

/// Removes the file or directory at `path`, if there's one.
fn remove_if_present(path: &Path) -> Result<(), String> {
    let removed = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    match removed {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
        _ => Ok(()),
    }
}

/// Runs `cmd`, failing unless it exits successfully.
fn exec(cmd: &mut Command) -> Result<(), String> {
    let status = cmd.status().map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
    if status.success() { Ok(()) } else { Err(format!("{} failed ({status})", cmd.get_program().to_string_lossy())) }
}

/// Runs `cmd` and returns its standard output, failing unless it exits successfully.
fn output(cmd: &mut Command) -> Result<String, String> {
    let out = cmd.output().map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
    if !out.status.success() {
        return Err(format!(
            "{} failed ({}): {}",
            cmd.get_program().to_string_lossy(),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Whether `program` is installed (on `PATH`).
fn installed(program: &str) -> bool {
    Command::new(program).arg("--help").output().is_ok()
}

/// The cargo that runs xtask, for the builds and cargo-about.
fn cargo() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".into())
}

/// THIRD-PARTY-LICENSES.html for the app's dependencies on `target`, from cargo-about with
/// `packaging/about.toml` and `about.hbs`.
fn write_notices(root: &Path, target: &str, out: &Path) -> Result<(), String> {
    if !Command::new(cargo()).args(["about", "--version"]).output().is_ok_and(|o| o.status.success()) {
        return Err("cargo-about isn't installed: cargo install cargo-about --locked --features cli".into());
    }
    exec(
        Command::new(cargo())
            .current_dir(root)
            .args(["about", "generate", "--config", "packaging/about.toml", "--manifest-path", "viewer/Cargo.toml"])
            .args(["--target", target, "--locked", "--fail", "--output-file"])
            .arg(out)
            .arg("packaging/about.hbs"),
    )
    .map_err(|e| format!("{e}: a dependency's license may not be accepted in packaging/about.toml"))
}

/// `cargo build --release` on the host; the binary's path.
fn build_native(root: &Path, target: &str) -> Result<PathBuf, String> {
    exec(Command::new(cargo()).current_dir(root).args([
        "build",
        "--release",
        "--locked",
        "-p",
        "pagurus-pdf",
        "--target",
        target,
    ]))?;
    Ok(root.join("target").join(target).join("release/pagurus-pdf"))
}

/// `cargo build --release` in [`CONTAINER_IMAGE`] with the host's Rust version, into
/// `target/container/`; the binary's path. Cargo's and rustup's homes are podman volumes, so
/// later builds reuse the toolchain and the downloaded crates.
fn build_in_container(root: &Path, target: &str) -> Result<PathBuf, String> {
    if !installed("podman") {
        return Err("podman isn't installed: install it, or build on the host with --native".into());
    }
    // The rustc next to the cargo running xtask: the toolchain the host would build with.
    let rustc = Path::new(&cargo()).with_file_name("rustc");
    let rustc = if rustc.exists() { rustc } else { PathBuf::from("rustc") };
    let version = output(Command::new(&rustc).arg("--version"))?;
    let toolchain = version.split_whitespace().nth(1).ok_or("rustc --version: no version")?.to_string();
    if toolchain.contains('-') {
        return Err(format!("the container builds with the host's stable Rust, but it's {toolchain}"));
    }
    let script = format!(
        "export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends ca-certificates curl gcc libc6-dev libxkbcommon-dev >/dev/null
if [ ! -x /root/.cargo/bin/rustup ]; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal --default-toolchain none
fi
/root/.cargo/bin/rustup toolchain install {toolchain} --profile minimal --target {target}
/root/.cargo/bin/cargo +{toolchain} build --release --locked -p pagurus-pdf --target {target}"
    );
    let mut src = root.as_os_str().to_owned();
    // `:z`: on SELinux hosts, a label the container may read and write (and the host still can).
    src.push(":/src:z");
    exec(
        Command::new("podman")
            .args(["run", "--rm", "--volume"])
            .arg(src)
            .args(["--volume", "pagurus-pdf-cargo:/root/.cargo", "--volume", "pagurus-pdf-rustup:/root/.rustup"])
            .args(["--workdir", "/src", "--env", "CARGO_TARGET_DIR=/src/target/container", CONTAINER_IMAGE])
            .args(["bash", "-euc", &script]),
    )?;
    Ok(root.join("target/container").join(target).join("release/pagurus-pdf"))
}

/// Writes `binary` without its symbols and debug info to `out`, and those to `symbols`; `out`
/// names `symbols` (`.gnu_debuglink`), so a debugger or `addr2line -e symbols` finds them.
fn strip(binary: &Path, out: &Path, symbols: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    exec(Command::new("objcopy").arg("--only-keep-debug").arg(binary).arg(symbols))?;
    let link = format!("--add-gnu-debuglink={}", symbols.display());
    exec(Command::new("objcopy").arg("--strip-all").arg(link).arg(binary).arg(out))?;
    for (path, mode) in [(out, 0o755), (symbols, 0o644)] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// Fails when the binary links more than libc, libm and libgcc_s, or needs a newer glibc than
/// `glibc_floor`. Reads the ELF headers with `readelf`, so it works for any target's binary.
fn check_binary(binary: &Path, glibc_floor: Option<[u32; 2]>) -> Result<(), String> {
    let readelf = |flag: &str| output(Command::new("readelf").env("LC_ALL", "C").arg(flag).arg(binary));
    let dynamic = readelf("-d")?;
    let extra = unexpected_libraries(&dynamic);
    if !extra.is_empty() {
        return Err(format!("{} links {}: load it at run time instead", binary.display(), extra.join(", ")));
    }
    let needs = glibc_needs(&readelf("-V")?);
    if let Some(floor) = glibc_floor {
        let newer = above_floor(&needs, floor);
        if !newer.is_empty() {
            return Err(format!(
                "{} needs {}, not in glibc {}.{}",
                binary.display(),
                newer.join(", "),
                floor[0],
                floor[1]
            ));
        }
    }
    println!("links only libc, libm and libgcc_s; needs up to {}", needs.last().map_or("no glibc version", |v| v));
    Ok(())
}

/// `desktop-file-validate` and `appstreamcli validate` on the staged tree's entry and metainfo,
/// each when it's installed.
fn validate_metadata(usr: &Path) -> Result<(), String> {
    let entry = usr.join(format!("share/applications/{APP_ID}.desktop"));
    let metainfo = usr.join(format!("share/metainfo/{APP_ID}.metainfo.xml"));
    if installed("desktop-file-validate") {
        exec(Command::new("desktop-file-validate").arg(&entry))?;
    } else {
        println!("desktop-file-validate isn't installed: the desktop entry isn't checked");
    }
    if installed("appstreamcli") {
        exec(Command::new("appstreamcli").args(["validate", "--no-net"]).arg(&metainfo))?;
    } else {
        println!("appstreamcli isn't installed: the metainfo isn't checked");
    }
    Ok(())
}

/// appimagetool for the host and the runtime for `arch`, under `target/appimage-tools/`,
/// downloaded when missing and checked against their SHA-256 every time.
fn appimage_tools(root: &Path, arch: &str) -> Result<(PathBuf, PathBuf), String> {
    let host = std::env::consts::ARCH;
    let dir = root.join("target/appimage-tools");
    let tool = fetch(
        &format!(
            "https://github.com/AppImage/appimagetool/releases/download/{APPIMAGETOOL_VERSION}/appimagetool-{host}.AppImage"
        ),
        &dir.join(format!("appimagetool-{APPIMAGETOOL_VERSION}-{host}.AppImage")),
        appimagetool_sha256(host).ok_or_else(|| format!("no appimagetool for a {host} host"))?,
        0o755,
    )?;
    let runtime = fetch(
        &format!("https://github.com/AppImage/type2-runtime/releases/download/{RUNTIME_VERSION}/runtime-{arch}"),
        &dir.join(format!("runtime-{RUNTIME_VERSION}-{arch}")),
        runtime_sha256(arch).ok_or_else(|| format!("no AppImage runtime for {arch}"))?,
        0o755,
    )?;
    Ok((tool, runtime))
}

/// Packs `dir/name` into `out` with `mode` (`-czf`, `-cf`): sorted, owned by root, no group or
/// world write (file times are kept, so it isn't byte-for-byte reproducible).
fn tar(dir: &Path, name: &str, mode: &str, out: &Path) -> Result<(), String> {
    exec(
        Command::new("tar")
            .args(["--sort=name", "--owner=0", "--group=0", "--numeric-owner", "--mode=go-w", mode])
            .arg(out)
            .arg("-C")
            .arg(dir)
            .arg(name),
    )
}

/// `path`, downloaded from `url` unless it's there, once its SHA-256 is `sha256`, with `mode`.
fn fetch(url: &str, path: &Path, sha256: &str, mode: u32) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let sum = |p: &Path| -> Result<String, String> {
        Ok(output(Command::new("sha256sum").arg(p))?.split_whitespace().next().unwrap_or_default().to_string())
    };
    if !path.exists() || sum(path)? != sha256 {
        let part = path.with_extension(format!("part{}", std::process::id()));
        if let Err(e) = exec(Command::new("curl").args(["--proto", "=https", "-sSfL", "-o"]).arg(&part).arg(url)) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        let got = sum(&part)?;
        if got != sha256 {
            let _ = std::fs::remove_file(&part);
            return Err(format!("{url}: SHA-256 {got}, expected {sha256}"));
        }
        std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

/// Packs `appdir` into `out` with `runtime` in front (zstd, no update information).
fn pack_appimage(appdir: &Path, appimagetool: &Path, runtime: &Path, arch: &str, out: &Path) -> Result<(), String> {
    remove_if_present(out)?;
    // APPIMAGE_EXTRACT_AND_RUN: appimagetool is an AppImage itself, and this runs it without FUSE.
    exec(
        Command::new(appimagetool)
            .env("APPIMAGE_EXTRACT_AND_RUN", "1")
            .env("ARCH", arch)
            .args(["--comp", "zstd", "--runtime-file"])
            .arg(runtime)
            .arg(appdir)
            .arg(out),
    )
}

/// Runs the AppImage headlessly (`--snap` of the test document, without FUSE), when it's for the
/// host's architecture.
fn smoke_test(root: &Path, appimage: &Path, arch: &str, work: &Path) -> Result<(), String> {
    if arch != std::env::consts::ARCH {
        println!("not run: the AppImage is for {arch}");
        return Ok(());
    }
    let snap = work.join("smoke-test.png");
    exec(
        Command::new(appimage)
            .current_dir(root)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .arg("--appimage-extract-and-run")
            .arg("fixtures/viewer-test.pdf")
            .arg("--snap")
            .arg(&snap)
            .args(["--at", "1"]),
    )?;
    if !snap.exists() {
        return Err(format!("the AppImage ran but wrote no {}", snap.display()));
    }
    println!("the AppImage ran: {}", snap.display());
    Ok(())
}

/// What goes into the staged tree besides the files committed in the repo.
pub struct Inputs<'a> {
    pub binary: &'a Path,
    pub notices: &'a Path,
}

/// Writes the release tree into `dest` (`dest/bin/…`, `dest/share/…`): `dest` is the AppDir's
/// `usr/`, or the tarball's top directory.
pub fn stage(root: &Path, inputs: &Inputs, dest: &Path) -> Result<(), String> {
    let mut copies: Vec<(PathBuf, String, u32)> = vec![
        (inputs.binary.to_path_buf(), "bin/pagurus-pdf".into(), 0o755),
        (root.join(format!("packaging/linux/{APP_ID}.desktop")), format!("share/applications/{APP_ID}.desktop"), 0o644),
        (
            root.join(format!("packaging/linux/{APP_ID}.metainfo.xml")),
            format!("share/metainfo/{APP_ID}.metainfo.xml"),
            0o644,
        ),
        (root.join("LICENSE.md"), "share/doc/pagurus-pdf/LICENSE.md".into(), 0o644),
        (inputs.notices.to_path_buf(), "share/doc/pagurus-pdf/THIRD-PARTY-LICENSES.html".into(), 0o644),
        (root.join("assets/pagurus-pdf-icon.svg"), format!("share/icons/hicolor/scalable/apps/{APP_ID}.svg"), 0o644),
    ];
    for size in crate::icons::ICON_SIZES {
        copies.push((
            root.join(format!("assets/icons/pagurus-pdf-icon-{size}.png")),
            format!("share/icons/hicolor/{size}x{size}/apps/{APP_ID}.png"),
            0o644,
        ));
    }
    for (from, to, mode) in copies {
        copy(&from, &dest.join(to), mode)?;
    }
    Ok(())
}

/// Writes the AppDir into `dest`: the staged tree as `usr/`, with the notices for the AppImage
/// runtime (ADR 0006) beside the others, and at the top `AppRun`, the desktop entry, the 256 px
/// icon and `.DirIcon`.
pub fn stage_appdir(root: &Path, inputs: &Inputs, dest: &Path) -> Result<(), String> {
    use std::os::unix::fs::symlink;
    stage(root, inputs, &dest.join("usr"))?;
    copy(
        &root.join("packaging/appimage-runtime/LICENSES.txt"),
        &dest.join("usr/share/doc/pagurus-pdf/APPIMAGE-RUNTIME-LICENSES.txt"),
        0o644,
    )?;
    // From the staged tree, so `stage` stays the one place that knows where they come from.
    for (staged, top) in [
        (format!("share/applications/{APP_ID}.desktop"), format!("{APP_ID}.desktop")),
        (format!("share/icons/hicolor/256x256/apps/{APP_ID}.png"), format!("{APP_ID}.png")),
    ] {
        copy(&dest.join("usr").join(staged), &dest.join(top), 0o644)?;
    }
    let link = |target: &str, name: &str| {
        symlink(target, dest.join(name)).map_err(|e| format!("{}: {e}", dest.join(name).display()))
    };
    link(&format!("{APP_ID}.png"), ".DirIcon")?;
    link("usr/bin/pagurus-pdf", "AppRun")
}

/// Writes the AppImage runtime's source download into `dest` (ADR 0006): the `archives` (the
/// fetched [`RUNTIME_SOURCES`]) under their own names, the runtime's notices, and a README on
/// rebuilding it.
pub fn runtime_source_tree(root: &Path, archives: &[PathBuf], dest: &Path) -> Result<(), String> {
    for archive in archives {
        let name = archive.file_name().ok_or_else(|| format!("{}: no file name", archive.display()))?;
        copy(archive, &dest.join(name), 0o644)?;
    }
    let dir = root.join("packaging/appimage-runtime");
    copy(&dir.join("LICENSES.txt"), &dest.join("APPIMAGE-RUNTIME-LICENSES.txt"), 0o644)?;
    copy(&dir.join("README.txt"), &dest.join("README.txt"), 0o644)
}

/// Writes the tarball's top directory into `dest`: the staged tree plus `install.sh` and
/// `uninstall.sh`.
pub fn tarball_tree(root: &Path, inputs: &Inputs, dest: &Path) -> Result<(), String> {
    stage(root, inputs, dest)?;
    for script in ["install.sh", "uninstall.sh"] {
        copy(&root.join("packaging/linux").join(script), &dest.join(script), 0o755)?;
    }
    Ok(())
}

/// The libraries `readelf -d` lists as NEEDED other than libc, libm, libgcc_s and the dynamic
/// loader: everything else (Wayland, X11, Vulkan, fontconfig) must be loaded at run time, not linked.
pub fn unexpected_libraries(readelf_dynamic: &str) -> Vec<String> {
    readelf_dynamic
        .lines()
        .filter(|line| line.contains("(NEEDED)"))
        .filter_map(|line| line.split_once("Shared library: [")?.1.strip_suffix(']'))
        .filter(|name| !(name.starts_with("ld-linux") || ["libc.so.6", "libm.so.6", "libgcc_s.so.1"].contains(name)))
        .map(String::from)
        .collect()
}

/// The glibc versions (`GLIBC_2.35`, …) `readelf -V` lists as needed, oldest first; the ones
/// that aren't numbers last.
pub fn glibc_needs(readelf_versions: &str) -> Vec<String> {
    let mut needs: Vec<String> = readelf_versions
        .lines()
        .filter_map(|line| line.split_once("Name: GLIBC_")?.1.split_whitespace().next())
        .map(|v| format!("GLIBC_{v}"))
        .collect();
    needs.sort_by_key(|v| glibc_number(v).map_or((1, vec![]), |n| (0, n)));
    needs.dedup();
    needs
}

/// `GLIBC_2.35` → `[2, 35]`; `None` for one that isn't a number (`GLIBC_ABI_DT_RELR`).
fn glibc_number(version: &str) -> Option<Vec<u32>> {
    version.strip_prefix("GLIBC_")?.split('.').map(|n| n.parse().ok()).collect()
}

/// The `needs` a glibc of version `floor` doesn't have: newer numbers, and every one that isn't
/// a number (they name features of newer glibcs, or glibc's private ABI).
pub fn above_floor(needs: &[String], floor: [u32; 2]) -> Vec<String> {
    needs.iter().filter(|v| glibc_number(v).is_none_or(|n| n.as_slice() > floor.as_slice())).cloned().collect()
}

/// Copies `from` to `to`, creating `to`'s directory, and sets its permissions to `mode`.
fn copy(from: &Path, to: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::copy(from, to).map_err(|e| format!("copying {} to {}: {e}", from.display(), to.display()))?;
    std::fs::set_permissions(to, std::fs::Permissions::from_mode(mode)).map_err(|e| format!("{}: {e}", to.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new empty directory under the system's temp directory, unique to this test.
    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtask-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Every file under `dir`, as paths relative to it, sorted.
    pub(crate) fn files(dir: &Path) -> Vec<String> {
        fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(base, &path, out);
                } else {
                    out.push(path.strip_prefix(base).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out.sort();
        out
    }

    /// A staged tree with a stand-in binary and notices file.
    pub(crate) fn staged(name: &str) -> PathBuf {
        let dir = temp_dir(name);
        let binary = dir.join("pagurus-pdf.in");
        let notices = dir.join("notices.in");
        std::fs::write(&binary, "binary").unwrap();
        std::fs::write(&notices, "notices").unwrap();
        let dest = dir.join("tree");
        stage(&crate::workspace_root(), &Inputs { binary: &binary, notices: &notices }, &dest).unwrap();
        dest
    }

    /// Runs `cmd`, and fails the test if it fails.
    fn exec_ok(cmd: &mut Command) {
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Runs `script` from `tree` with `PREFIX=prefix`, and fails the test if it fails.
    fn run_script(tree: &Path, script: &str, prefix: &Path) {
        let out = std::process::Command::new(tree.join(script)).env("PREFIX", prefix).output().unwrap();
        assert!(out.status.success(), "{script}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// The tarball's install.sh copies the tree into PREFIX with an absolute Exec= path (quoted,
    /// `%` doubled), and uninstall.sh removes exactly those files again: what was in PREFIX
    /// before stays, and caches the desktop tools regenerate may be left. A relative PREFIX is
    /// refused (it would be taken from the script's directory).
    #[test]
    fn install_puts_the_tree_into_prefix_and_uninstall_removes_exactly_it() {
        let dir = temp_dir("install");
        let binary = dir.join("pagurus-pdf.in");
        let notices = dir.join("notices.in");
        std::fs::write(&binary, "binary").unwrap();
        std::fs::write(&notices, "notices").unwrap();
        let tree = dir.join("pagurus-pdf-0.1.0-x86_64");
        tarball_tree(&crate::workspace_root(), &Inputs { binary: &binary, notices: &notices }, &tree).unwrap();

        let prefix = dir.join("my 100% (new) prefix");
        std::fs::create_dir_all(prefix.join("share/applications")).unwrap();
        std::fs::write(prefix.join("share/applications/other.desktop"), "[Desktop Entry]\n").unwrap();
        let before = files(&prefix);

        run_script(&tree, "install.sh", &prefix);
        let installed = files(&prefix);
        for file in files(&tree).iter().filter(|f| f.starts_with("bin/") || f.starts_with("share/")) {
            assert!(installed.contains(file), "{file} isn't installed: {installed:?}");
        }
        let entry = std::fs::read_to_string(prefix.join(format!("share/applications/{APP_ID}.desktop"))).unwrap();
        let exec: Vec<&str> = entry.lines().filter(|l| l.starts_with("Exec=")).collect();
        let escaped = prefix.display().to_string().replace('%', "%%");
        assert_eq!(exec, [format!("Exec=\"{escaped}/bin/pagurus-pdf\" %F")]);
        if super::installed("desktop-file-validate") {
            exec_ok(
                Command::new("desktop-file-validate").arg(prefix.join(format!("share/applications/{APP_ID}.desktop"))),
            );
        }
        assert!(entry.contains("Name=Pagurus PDF\n"));
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(prefix.join("bin/pagurus-pdf")).unwrap().permissions(),
        );
        assert_eq!(mode & 0o777, 0o755);

        for script in ["install.sh", "uninstall.sh"] {
            let out = Command::new(tree.join(script)).env("PREFIX", "relative").output().unwrap();
            assert!(!out.status.success(), "{script} took a relative PREFIX");
        }
        run_script(&tree, "uninstall.sh", &prefix);
        let after: Vec<String> = files(&prefix).into_iter().filter(|f| !f.ends_with("mimeinfo.cache")).collect();
        assert_eq!(after, before);
    }

    #[test]
    fn only_libc_libm_and_libgcc_s_are_linked() {
        let dynamic = " 0x0000000000000001 (NEEDED)             Shared library: [libgcc_s.so.1]
 0x0000000000000001 (NEEDED)             Shared library: [libm.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [ld-linux-x86-64.so.2]
 0x000000000000000c (INIT)               0x5a000
";
        assert_eq!(unexpected_libraries(dynamic), Vec::<String>::new());
        let aarch64 = " 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [ld-linux-aarch64.so.1]
";
        assert_eq!(unexpected_libraries(aarch64), Vec::<String>::new());
        let more = format!(
            "{dynamic} 0x0000000000000001 (NEEDED)             Shared library: [libfontconfig.so.1]\n 0x0000000000000001 (NEEDED)             Shared library: [libwayland-client.so.0]\n"
        );
        assert_eq!(unexpected_libraries(&more), ["libfontconfig.so.1", "libwayland-client.so.0"]);
    }

    /// `readelf -V`'s version needs: the GCC_ ones don't count, versions compare as numbers, and
    /// a glibc version that isn't a number (one only newer glibcs have) is never within a floor.
    #[test]
    fn glibc_versions_above_the_floor_fail() {
        let needs = "Version needs section '.gnu.version_r' contains 3 entries:
 Addr: 0x00000000000017f8  Offset: 0x000017f8  Link: 8 (.dynstr)
  000000: Version: 1  File: libgcc_s.so.1  Cnt: 1
  0x0040:   Name: GCC_4.2.0  Flags: none  Version: 27
  0x0010: Version: 1  File: libm.so.6  Cnt: 2
  0x0070:   Name: GLIBC_2.2.5  Flags: none  Version: 9
  0x00a0:   Name: GLIBC_2.35  Flags: none  Version: 7
  0x0020: Version: 1  File: libc.so.6  Cnt: 3
  0x00e0:   Name: GLIBC_2.9  Flags: none  Version: 13
  0x0140:   Name: GLIBC_2.18  Flags: WEAK  Version: 25
  0x01c0:   Name: GLIBC_2.34  Flags: none  Version: 2
";
        assert_eq!(glibc_needs(needs), ["GLIBC_2.2.5", "GLIBC_2.9", "GLIBC_2.18", "GLIBC_2.34", "GLIBC_2.35"]);
        assert_eq!(above_floor(&glibc_needs(needs), [2, 35]), Vec::<String>::new());
        assert_eq!(above_floor(&glibc_needs(needs), [2, 34]), ["GLIBC_2.35"]);
        let newer = format!("{needs}  0x01d0:   Name: GLIBC_ABI_DT_RELR  Flags: none  Version: 28\n");
        assert_eq!(above_floor(&glibc_needs(&newer), [2, 35]), ["GLIBC_ABI_DT_RELR"]);
    }

    /// The AppDir is the staged tree under `usr/`, plus what the AppImage format needs at the top
    /// and the notices for the runtime in front of the image (which the tarball doesn't have).
    #[test]
    fn the_appdir_has_the_staged_tree_the_top_level_files_and_the_runtime_notices() {
        let dir = temp_dir("appdir");
        let binary = dir.join("pagurus-pdf.in");
        let notices = dir.join("notices.in");
        std::fs::write(&binary, "binary").unwrap();
        std::fs::write(&notices, "notices").unwrap();
        let appdir = dir.join("AppDir");
        stage_appdir(&crate::workspace_root(), &Inputs { binary: &binary, notices: &notices }, &appdir).unwrap();

        let all = files(&appdir);
        let top: Vec<&String> = all.iter().filter(|f| !f.starts_with("usr/")).collect();
        assert_eq!(
            top,
            [".DirIcon", "AppRun", "io.github.jstucke.PagurusPDF.desktop", "io.github.jstucke.PagurusPDF.png"]
        );
        let usr: Vec<String> = all.iter().filter_map(|f| f.strip_prefix("usr/")).map(String::from).collect();
        let mut expected = files(&staged("appdir-stage"));
        expected.push("share/doc/pagurus-pdf/APPIMAGE-RUNTIME-LICENSES.txt".into());
        expected.sort();
        assert_eq!(usr, expected);
        assert_eq!(std::fs::read_link(appdir.join("AppRun")).unwrap(), Path::new("usr/bin/pagurus-pdf"));
        assert_eq!(std::fs::read_link(appdir.join(".DirIcon")).unwrap(), Path::new("io.github.jstucke.PagurusPDF.png"));
        let runtime_notices =
            std::fs::read_to_string(appdir.join("usr/share/doc/pagurus-pdf/APPIMAGE-RUNTIME-LICENSES.txt")).unwrap();
        assert!(runtime_notices.contains(&format!("type2-runtime {RUNTIME_VERSION}")));
        assert!(runtime_notices.contains("libfuse 3.15.0"));
        assert!(runtime_notices.contains("GNU LESSER GENERAL PUBLIC LICENSE\n                       Version 2.1"));
    }

    /// The runtime's source download: the source archives as fetched, under their own names, the
    /// notices, and a README on rebuilding the runtime and repacking the AppImage with it. Every
    /// pinned archive is one the README names.
    #[test]
    fn the_runtime_source_tree_has_the_source_archives_the_notices_and_a_readme() {
        let dir = temp_dir("runtime-source");
        let archives: Vec<PathBuf> = ["runtime.tar.gz", "libfuse.tar.xz"].iter().map(|name| dir.join(name)).collect();
        for archive in &archives {
            std::fs::write(archive, archive.file_name().unwrap().as_encoded_bytes()).unwrap();
        }
        let tree = dir.join("tree");
        runtime_source_tree(&crate::workspace_root(), &archives, &tree).unwrap();
        assert_eq!(files(&tree), ["APPIMAGE-RUNTIME-LICENSES.txt", "README.txt", "libfuse.tar.xz", "runtime.tar.gz"]);
        let read = |name: &str| std::fs::read_to_string(tree.join(name)).unwrap();
        assert_eq!(read("runtime.tar.gz"), "runtime.tar.gz");
        let readme = read("README.txt");
        assert!(readme.contains("--appimage-extract"));
        assert!(RUNTIME_SOURCES[0].file.contains(RUNTIME_VERSION), "the runtime source isn't the runtime's version");
        for source in RUNTIME_SOURCES {
            assert!(readme.contains(source.file), "README.txt doesn't name {}", source.file);
        }
    }

    /// Stripping leaves a binary without symbols or debug info that names the symbols file (by
    /// its file name) for debuggers, and a symbols file that has them. Tried on this test binary.
    #[test]
    fn stripping_moves_the_symbols_into_a_file_the_binary_names() {
        let dir = temp_dir("strip");
        let stripped = dir.join("pagurus-pdf");
        let symbols = dir.join("pagurus-pdf-0.1.0-x86_64.debug");
        strip(&std::env::current_exe().unwrap(), &stripped, &symbols).unwrap();
        let sections = |p: &Path| output(Command::new("readelf").args(["-S", "-W"]).arg(p).env("LC_ALL", "C")).unwrap();
        let (binary, debug) = (sections(&stripped), sections(&symbols));
        // `.debug_gdb_scripts` stays: it's loaded with the program (gdb's Rust pretty-printers).
        for section in [".symtab", ".debug_info", ".debug_line"] {
            assert!(!binary.contains(section), "{section} is left: {binary}");
        }
        assert!(binary.contains(".gnu_debuglink"));
        assert!(debug.contains(".symtab"), "{debug}");
        let link = output(Command::new("readelf").args(["-p", ".gnu_debuglink"]).arg(&stripped)).unwrap();
        assert!(link.contains("pagurus-pdf-0.1.0-x86_64.debug"), "{link}");
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&stripped).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o755);
    }

    #[test]
    fn the_staged_tree_has_the_binary_entry_metainfo_icons_and_notices() {
        let dest = staged("stage");
        assert_eq!(
            files(&dest),
            [
                "bin/pagurus-pdf",
                "share/applications/io.github.jstucke.PagurusPDF.desktop",
                "share/doc/pagurus-pdf/LICENSE.md",
                "share/doc/pagurus-pdf/THIRD-PARTY-LICENSES.html",
                "share/icons/hicolor/128x128/apps/io.github.jstucke.PagurusPDF.png",
                "share/icons/hicolor/16x16/apps/io.github.jstucke.PagurusPDF.png",
                "share/icons/hicolor/24x24/apps/io.github.jstucke.PagurusPDF.png",
                "share/icons/hicolor/256x256/apps/io.github.jstucke.PagurusPDF.png",
                "share/icons/hicolor/32x32/apps/io.github.jstucke.PagurusPDF.png",
                "share/icons/hicolor/48x48/apps/io.github.jstucke.PagurusPDF.png",
                "share/icons/hicolor/512x512/apps/io.github.jstucke.PagurusPDF.png",
                "share/icons/hicolor/64x64/apps/io.github.jstucke.PagurusPDF.png",
                "share/icons/hicolor/scalable/apps/io.github.jstucke.PagurusPDF.svg",
                "share/metainfo/io.github.jstucke.PagurusPDF.metainfo.xml",
            ]
        );
        assert_eq!(std::fs::read_to_string(dest.join("bin/pagurus-pdf")).unwrap(), "binary");
        let notices = dest.join("share/doc/pagurus-pdf/THIRD-PARTY-LICENSES.html");
        assert_eq!(std::fs::read_to_string(notices).unwrap(), "notices");
        let mode =
            |p: &str| std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(dest.join(p)).unwrap().permissions());
        assert_eq!(mode("bin/pagurus-pdf") & 0o777, 0o755);
        assert_eq!(mode("share/metainfo/io.github.jstucke.PagurusPDF.metainfo.xml") & 0o777, 0o644);
    }
}
