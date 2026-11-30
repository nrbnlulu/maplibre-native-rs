use downloader::{Download, Downloader};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs};

const RELEASE: &str =
    "https://github.com/nrbnlulu/maplibre-flutter/releases/download/mln-core-a33d3f00-r1";
const HEADERS: &[&str] = &[
    "maplibre-native-headers.tar.gz",
    "webgpu-cpp/webgpu.hpp",
    "src/mln/gfx/offscreen_texture.hpp",
];
const UNIX_LIBRARIES: &[&str] = &[
    "libmbgl-core.a",
    "libmbgl-freetype.a",
    "libmbgl-harfbuzz.a",
    "libmbgl-vendor-csscolorparser.a",
    "libmbgl-vendor-parsedate.a",
    "libmbgl-vendor-sqlite.a",
    "vendor/maplibre-tile-spec/cpp/libmlt-cpp.a",
    "vendor/maplibre-tile-spec/cpp/libfastpfor-lib.a",
];
const LINUX_STATIC_ICU: &[&str] = &["libicui18n.a", "libicuuc.a", "libicudata.a"];
const WINDOWS_LIBRARIES: &[&str] = &[
    "lib/mbgl-freetype.lib",
    "lib/mbgl-harfbuzz.lib",
    "lib/mbgl-vendor-csscolorparser.lib",
    "lib/mbgl-vendor-parsedate.lib",
    "lib/mbgl-vendor-sqlite.lib",
    "lib/mbgl-vendor-nunicode.lib",
    "lib/mlt-cpp.lib",
    "lib/fastpfor-lib.lib",
    "lib/icuin.lib",
    "lib/icuuc.lib",
    "lib/icudt.lib",
    "lib/libpng16.lib",
    "lib/jpeg.lib",
    "lib/libwebp.lib",
    "lib/libsharpyuv.lib",
    "lib/libuv.lib",
    "lib/libcurl.lib",
    "lib/zlib.lib",
];
const WINDOWS_WEBGPU_SHIM: &str = "webgpu-cpp/webgpu/webgpu_cpp.h";

pub(super) struct Bundle {
    asset: &'static str,
    sha256: &'static str,
    core: &'static str,
    libraries: &'static [&'static str],
    unicode: Option<&'static str>,
    static_icu: &'static [&'static str],
}

impl Bundle {
    pub(super) fn for_target(target: &str) -> Option<Self> {
        match target {
            "x86_64-unknown-linux-gnu" => Some(Self {
                asset: "maplibre-native-linux-x86_64-static-icu78.3-ffi-a33d3f00.tar.gz",
                sha256: "41b16c21fc74d13b6719ffd652a03cdea7e1eb44d6d8f7365d71084dfa186b22",
                core: "libmbgl-core.a",
                libraries: UNIX_LIBRARIES,
                unicode: Some("libmbgl-vendor-nunicode.a"),
                static_icu: LINUX_STATIC_ICU,
            }),
            "aarch64-linux-android" => Some(Self {
                asset: "maplibre-native-android-arm64-v8a-api24-ffi-a33d3f00-relwithdebinfo.tar.gz",
                sha256: "762785758ab044c14d52ac327caaefb941ea4fc8e9509d808aff0517ae7f70af",
                core: "libmbgl-core.a",
                libraries: UNIX_LIBRARIES,
                unicode: Some("libmbgl-vendor-icu.a"),
                static_icu: &[],
            }),
            "x86_64-pc-windows-msvc" => Some(Self {
                asset: "maplibre-native-windows-x86_64-msvc-ffi-a33d3f00.tar.gz",
                sha256: "23145f848c5743ac8f2d9e46b299e89614ee2f2f335251b69d02d69849755dea",
                core: "lib/mbgl-core.lib",
                libraries: WINDOWS_LIBRARIES,
                unicode: None,
                static_icu: &[],
            }),
            _ => None,
        }
    }

    fn files(&self) -> impl Iterator<Item = &str> {
        HEADERS
            .iter()
            .chain(self.libraries)
            .chain(self.static_icu)
            .copied()
            .chain([self.core])
            .chain(self.unicode)
            .chain(self.core.ends_with(".lib").then_some(WINDOWS_WEBGPU_SHIM))
    }

    pub(super) fn core_library(&self, directory: &Path) -> PathBuf {
        directory.join(self.core)
    }

    pub(super) fn link_static_icu(&self) {
        for file in self.static_icu {
            let name = file.strip_prefix("lib").unwrap().strip_suffix(".a").unwrap();
            println!("cargo:rustc-link-lib=static={name}");
        }
    }

    pub(super) fn link_windows_dependencies() {
        for file in WINDOWS_LIBRARIES {
            let name = Path::new(file).file_stem().unwrap().to_str().unwrap();
            println!("cargo:rustc-link-lib=static={name}");
        }
        // Windows SDK imports used by the core, static curl and libuv.
        for name in [
            "advapi32", "bcrypt", "crypt32", "gdi32", "iphlpapi", "ole32", "opengl32", "secur32",
            "shell32", "user32", "userenv", "uuid", "ws2_32",
        ] {
            println!("cargo:rustc-link-lib={name}");
        }
    }

    fn is_complete(&self, path: &Path) -> bool {
        self.files().all(|file| {
            path.join(file)
                .metadata()
                .is_ok_and(|metadata| metadata.is_file() && metadata.len() != 0)
        })
    }

    fn prepare_headers(&self, path: &Path) -> Result<(), Box<dyn Error>> {
        if self.core.ends_with(".lib") {
            // The Windows archive contains a CMake-generated include of the build runner's
            // absolute path. Keep the shim and its macros, but resolve its sibling locally.
            let shim = path.join(WINDOWS_WEBGPU_SHIM);
            let contents = fs::read_to_string(&shim)?;
            let mut contents = contents
                .lines()
                .map(|line| {
                    if line.starts_with("#include \"") && line.ends_with("/webgpu.hpp\"") {
                        "#include \"../webgpu.hpp\""
                    } else {
                        line
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            contents.push('\n');
            fs::write(shim, contents)?;
        }
        Ok(())
    }

    pub(super) fn install(&self) -> Result<PathBuf, Box<dyn Error>> {
        println!("cargo:rerun-if-env-changed=MLN_CORE_CACHE_DIR");
        let root = env::var_os("MLN_CORE_CACHE_DIR").map_or_else(
            || {
                PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"))
                    .join("released-cores")
            },
            PathBuf::from,
        );
        fs::create_dir_all(&root)?;
        // MSVC does not reliably search include paths with the verbatim prefix returned by
        // canonicalize on Windows. The lock file still coordinates access through path aliases.
        let root = std::path::absolute(root)?;
        let ready = if self.core.ends_with(".lib") {
            // Keep previously unpacked copies with the non-relocatable header out of this cache.
            root.join("windows-v2").join(self.sha256)
        } else {
            root.join(self.sha256)
        };

        // An optional shared cache can be used by several independent Cargo builds.
        let lock = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(format!("{}.lock", self.sha256)))?;
        lock.lock()?;
        if !self.is_complete(&ready) {
            let stage = tempfile::tempdir_in(&root)?;
            let url = format!("{RELEASE}/{}", self.asset);
            println!("cargo:warning=Downloading precompiled MapLibre Native from {url}");
            let mut downloader = Downloader::builder()
                .download_folder(stage.path())
                .timeout(Duration::from_secs(1800))
                .build()?;
            for result in downloader.download(&[Download::new(&url)])? {
                result?;
            }
            let archive = stage.path().join(self.asset);
            let actual = sha256::try_digest(archive.as_path())?;
            if actual != self.sha256 {
                return Err(format!(
                    "SHA-256 mismatch for {}: expected {}, got {actual}",
                    self.asset, self.sha256
                )
                .into());
            }
            let tar = flate2::read::GzDecoder::new(fs::File::open(archive)?);
            tar::Archive::new(tar).unpack(stage.path())?;
            let extracted = stage.path().join("mln-core");
            self.prepare_headers(&extracted)?;
            if !self.is_complete(&extracted) {
                return Err(format!("Incomplete MapLibre Native bundle: {}", self.asset).into());
            }
            if ready.exists() {
                fs::remove_dir_all(&ready)?;
            }
            fs::create_dir_all(ready.parent().expect("cache directory has a parent"))?;
            fs::rename(extracted, &ready)?;
        }
        for file in self.files() {
            println!("cargo:rerun-if-changed={}", ready.join(file).display());
        }
        Ok(ready)
    }
}
