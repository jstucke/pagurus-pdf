//! `cargo xtask release`: builds the AppImage and the tarball in `target/release-dist/`, and
//! `cargo xtask notices`: the third-party license notices on their own (the license check).
//!
//! The binary is built in an Ubuntu 22.04 container (podman), so it runs with glibc 2.35 and
//! newer, or on the host with `--native`. Both downloads are made from the same staged tree
//! ([`stage`]); the packaging files it takes are in `packaging/`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The app id: the desktop entry's and metainfo's file names, and the icon name.
pub const APP_ID: &str = "io.github.jstucke.PagurusPDF";

pub const DEFAULT_TARGET: &str = "x86_64-unknown-linux-gnu";
/// The container the release is built in: its glibc ([`GLIBC_FLOOR`]) is the oldest the release
/// runs on.
const CONTAINER_IMAGE: &str = "docker.io/library/ubuntu:22.04";
const GLIBC_FLOOR: [u32; 2] = [2, 35];

/// appimagetool (runs on the host) and the AppImage runtime it puts in front of the image (one
/// for the target), pinned releases checked against their SHA-256.
const APPIMAGETOOL_VERSION: &str = "1.9.1";
const RUNTIME_VERSION: &str = "20251108";

fn appimagetool_sha256(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"),
        "aarch64" => Some("f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158"),
        _ => None,
    }
}

fn runtime_sha256(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"),
        "aarch64" => Some("00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444"),
        _ => None,
    }
}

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
    match std::fs::remove_dir_all(&work) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", work.display())),
        _ => {}
    }
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;

    // What's quick and can fail comes before the long build.
    step("third-party notices");
    let notices = work.join("THIRD-PARTY-LICENSES.html");
    write_notices(root, &target, &notices)?;
    step("appimagetool");
    let (appimagetool, runtime) = appimage_tools(root, &arch)?;

    let binary = if native {
        step(&format!("building on the host for {target}"));
        build_native(root, &target)?
    } else {
        step(&format!("building in {CONTAINER_IMAGE} for {target}"));
        build_in_container(root, &target)?
    };
    step("checking the binary");
    check_binary(&binary, !native)?;
    let inputs = Inputs { binary: &binary, notices: &notices };

    step("AppImage");
    let appdir = work.join("AppDir");
    stage(root, &inputs, &appdir.join("usr"))?;
    validate_metadata(&appdir.join("usr"))?;
    let appimage = dist.join(format!("Pagurus_PDF-{version}-{arch}.AppImage"));
    build_appimage(&appdir, &appimagetool, &runtime, &arch, &appimage)?;
    smoke_test(root, &appimage, &arch, &work)?;

    step("tarball");
    let name = format!("pagurus-pdf-{version}-{arch}");
    tarball_tree(root, &inputs, &work.join(&name))?;
    let tarball = dist.join(format!("{name}.tar.gz"));
    exec(
        Command::new("tar")
            .args(["--sort=name", "--owner=0", "--group=0", "--numeric-owner", "--mode=go-w", "-czf"])
            .arg(&tarball)
            .arg("-C")
            .arg(&work)
            .arg(&name),
    )?;

    println!("\n{}\n{}", appimage.display(), tarball.display());
    Ok(())
}

/// `cargo xtask notices [FILE]`: writes the notices (default `target/THIRD-PARTY-LICENSES.html`),
/// failing when a dependency's license isn't accepted in `packaging/about.toml`.
pub fn notices(root: &Path, args: &[&str]) -> Result<(), String> {
    let out = match args {
        [] => root.join("target/THIRD-PARTY-LICENSES.html"),
        [file] => PathBuf::from(file),
        _ => return Err("usage: cargo xtask notices [FILE]".into()),
    };
    write_notices(root, DEFAULT_TARGET, &out)?;
    println!("{}", out.display());
    Ok(())
}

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
    let rustc = output(Command::new("rustc").arg("--version"))?;
    let toolchain = rustc.split_whitespace().nth(1).ok_or("rustc --version: no version")?.to_string();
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
    src.push(":/src:Z");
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

/// Fails when the binary links more than libc, libm and libgcc_s, or (`floor`) needs a newer
/// glibc than [`GLIBC_FLOOR`].
fn check_binary(binary: &Path, floor: bool) -> Result<(), String> {
    let ldd = output(Command::new("ldd").arg(binary))?;
    let extra = unexpected_libraries(&ldd);
    if !extra.is_empty() {
        return Err(format!("the binary links {}: load it at run time instead\n{ldd}", extra.join(", ")));
    }
    let bytes = std::fs::read(binary).map_err(|e| format!("{}: {e}", binary.display()))?;
    let glibc = highest_glibc(&bytes).ok_or("the binary names no GLIBC_ version")?;
    let shown = glibc.iter().map(u32::to_string).collect::<Vec<_>>().join(".");
    if floor && glibc > GLIBC_FLOOR.to_vec() {
        return Err(format!("the binary needs glibc {shown}, newer than {GLIBC_FLOOR:?}"));
    }
    println!("links only libc, libm and libgcc_s; needs glibc {shown}");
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
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tool = fetch(
        &format!(
            "https://github.com/AppImage/appimagetool/releases/download/{APPIMAGETOOL_VERSION}/appimagetool-{host}.AppImage"
        ),
        &dir.join(format!("appimagetool-{APPIMAGETOOL_VERSION}-{host}.AppImage")),
        appimagetool_sha256(host).ok_or_else(|| format!("no appimagetool for a {host} host"))?,
    )?;
    let runtime = fetch(
        &format!("https://github.com/AppImage/type2-runtime/releases/download/{RUNTIME_VERSION}/runtime-{arch}"),
        &dir.join(format!("runtime-{RUNTIME_VERSION}-{arch}")),
        runtime_sha256(arch).ok_or_else(|| format!("no AppImage runtime for {arch}"))?,
    )?;
    Ok((tool, runtime))
}

/// `path`, downloaded from `url` unless it's there, once its SHA-256 is `sha256`; executable.
fn fetch(url: &str, path: &Path, sha256: &str) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let sum = |p: &Path| -> Result<String, String> {
        Ok(output(Command::new("sha256sum").arg(p))?.split_whitespace().next().unwrap_or_default().to_string())
    };
    if !path.exists() || sum(path)? != sha256 {
        let part = path.with_extension("part");
        exec(Command::new("curl").args(["--proto", "=https", "-sSfL", "-o"]).arg(&part).arg(url))?;
        let got = sum(&part)?;
        if got != sha256 {
            let _ = std::fs::remove_file(&part);
            return Err(format!("{url}: SHA-256 {got}, expected {sha256}"));
        }
        std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

/// Turns the staged `appdir` (its `usr/`) into an AppDir — `AppRun`, the desktop entry and the
/// 256 px icon at the top, `.DirIcon` — and packs it into `out` (zstd, no update information).
fn build_appimage(appdir: &Path, appimagetool: &Path, runtime: &Path, arch: &str, out: &Path) -> Result<(), String> {
    use std::os::unix::fs::symlink;
    let link = |target: &str, name: &str| {
        symlink(target, appdir.join(name)).map_err(|e| format!("{}: {e}", appdir.join(name).display()))
    };
    copy(
        &appdir.join(format!("usr/share/applications/{APP_ID}.desktop")),
        &appdir.join(format!("{APP_ID}.desktop")),
        0o644,
    )?;
    copy(
        &appdir.join(format!("usr/share/icons/hicolor/256x256/apps/{APP_ID}.png")),
        &appdir.join(format!("{APP_ID}.png")),
        0o644,
    )?;
    link(&format!("{APP_ID}.png"), ".DirIcon")?;
    link("usr/bin/pagurus-pdf", "AppRun")?;
    match std::fs::remove_file(out) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", out.display())),
        _ => {}
    }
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

/// Writes the tarball's top directory into `dest`: the staged tree plus `install.sh` and
/// `uninstall.sh`.
pub fn tarball_tree(root: &Path, inputs: &Inputs, dest: &Path) -> Result<(), String> {
    stage(root, inputs, dest)?;
    for script in ["install.sh", "uninstall.sh"] {
        copy(&root.join("packaging/linux").join(script), &dest.join(script), 0o755)?;
    }
    Ok(())
}

/// The libraries in `ldd`'s output other than libc, libm, libgcc_s, the dynamic loader and the
/// vDSO: everything else (Wayland, X11, Vulkan, fontconfig) must be loaded at run time, not linked.
pub fn unexpected_libraries(ldd: &str) -> Vec<String> {
    ldd.lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(|name| name.rsplit('/').next().unwrap_or(name))
        .filter(|name| {
            !(name.starts_with("linux-vdso.so")
                || name.starts_with("ld-linux")
                || ["libc.so.6", "libm.so.6", "libgcc_s.so.1"].contains(name))
        })
        .map(String::from)
        .collect()
}

/// The highest glibc symbol version (`GLIBC_2.35` → `[2, 35]`) named in an ELF binary's bytes.
pub fn highest_glibc(binary: &[u8]) -> Option<Vec<u32>> {
    const TAG: &[u8] = b"GLIBC_";
    let mut highest: Option<Vec<u32>> = None;
    for start in binary.windows(TAG.len()).enumerate().filter(|(_, w)| *w == TAG).map(|(i, _)| i + TAG.len()) {
        let len = binary[start..].iter().take_while(|b| b.is_ascii_digit() || **b == b'.').count();
        let version: Option<Vec<u32>> =
            std::str::from_utf8(&binary[start..start + len]).ok()?.split('.').map(|n| n.parse().ok()).collect();
        if let Some(version) = version.filter(|v| v.len() >= 2)
            && highest.as_ref().is_none_or(|h| version > *h)
        {
            highest = Some(version);
        }
    }
    highest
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

    /// Runs `script` from `tree` with `PREFIX=prefix`, and fails the test if it fails.
    fn run_script(tree: &Path, script: &str, prefix: &Path) {
        let out = std::process::Command::new(tree.join(script)).env("PREFIX", prefix).output().unwrap();
        assert!(out.status.success(), "{script}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// The tarball's install.sh copies the tree into PREFIX with an absolute Exec= path (quoted
    /// for a path with a space), and uninstall.sh removes exactly those files again: what was in
    /// PREFIX before stays, and caches the desktop tools regenerate may be left.
    #[test]
    fn install_puts_the_tree_into_prefix_and_uninstall_removes_exactly_it() {
        let dir = temp_dir("install");
        let binary = dir.join("pagurus-pdf.in");
        let notices = dir.join("notices.in");
        std::fs::write(&binary, "binary").unwrap();
        std::fs::write(&notices, "notices").unwrap();
        let tree = dir.join("pagurus-pdf-0.1.0-x86_64");
        tarball_tree(&crate::workspace_root(), &Inputs { binary: &binary, notices: &notices }, &tree).unwrap();

        let prefix = dir.join("my prefix");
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
        assert_eq!(exec, [format!("Exec=\"{}/bin/pagurus-pdf\" %F", prefix.display())]);
        assert!(entry.contains("Name=Pagurus PDF\n"));
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(prefix.join("bin/pagurus-pdf")).unwrap().permissions(),
        );
        assert_eq!(mode & 0o777, 0o755);

        run_script(&tree, "uninstall.sh", &prefix);
        let after: Vec<String> = files(&prefix).into_iter().filter(|f| !f.ends_with("mimeinfo.cache")).collect();
        assert_eq!(after, before);
    }

    #[test]
    fn only_libc_libm_and_libgcc_s_are_linked() {
        let ldd = "\tlinux-vdso.so.1 (0x00007fe496931000)
\tlibgcc_s.so.1 => /lib/x86_64-linux-gnu/libgcc_s.so.1 (0x00007fe4968da000)
\tlibm.so.6 => /lib/x86_64-linux-gnu/libm.so.6 (0x00007fe4967f1000)
\tlibc.so.6 => /lib/x86_64-linux-gnu/libc.so.6 (0x00007fe493800000)
\t/lib64/ld-linux-x86-64.so.2 (0x00007fe496933000)
";
        assert_eq!(unexpected_libraries(ldd), Vec::<String>::new());
        let aarch64 = "\tlinux-vdso.so.1 (0x0000ffff8a1b0000)
\tlibc.so.6 => /lib/aarch64-linux-gnu/libc.so.6 (0x0000ffff89f90000)
\t/lib/ld-linux-aarch64.so.1 (0x0000ffff8a170000)
";
        assert_eq!(unexpected_libraries(aarch64), Vec::<String>::new());
        let more = format!(
            "{ldd}\tlibfontconfig.so.1 => /lib/x86_64-linux-gnu/libfontconfig.so.1 (0x1)\n\tlibwayland-client.so.0 => not found\n"
        );
        assert_eq!(unexpected_libraries(&more), ["libfontconfig.so.1", "libwayland-client.so.0"]);
    }

    #[test]
    fn the_highest_glibc_version_compares_numerically() {
        let dynstr = b"\0memcpy\0GLIBC_2.2.5\0GLIBC_2.9\0GLIBC_PRIVATE\0GLIBC_2.35\0GLIBC_2.4\0";
        assert_eq!(highest_glibc(dynstr), Some(vec![2, 35]));
        assert_eq!(highest_glibc(b"\0GLIBC_2.2.5\0GLIBCXX_3.4\0"), Some(vec![2, 2, 5]));
        assert_eq!(highest_glibc(b"no versions here"), None);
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
