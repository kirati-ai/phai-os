//! Which Vulkan drivers to load, on Linux: only the one for the card the kernel drives (phai-os, the
//! owner, 2026-12-15: "ลดเลย", phai-display at most 64 MiB). Vulkan's loader opens every driver it is
//! told of to look for a card, and keeps them: on Alpine, AMD's (libvulkan_radeon) brings LLVM with it,
//! 31 MiB, on a machine that has an Intel card or none (QEMU). So, before Vulkan starts, the kernel's
//! own name for each card (DRM_IOCTL_VERSION, lifted from phai-os's phai-drm: sysfs names the bus's
//! driver on some machines, "virtio-pci" for QEMU's virtio-gpu) picks the driver files, and the loader
//! is told only those (VK_DRIVER_FILES, and VK_ICD_FILENAMES for older loaders).
//!
//! What if: no card with a Vulkan driver (QEMU's virtio-gpu without venus, bochs, simpledrm, a
//! server's plain chip): Vulkan is never started, the CPU draws, as before; two cards (a laptop's
//! Intel and AMD): both drivers; the person set VK_DRIVER_FILES or VK_ICD_FILENAMES already: theirs is
//! kept; `PHAI_GPU=any` (to try the card's path where there is none): every driver, as before; a
//! card's node that cannot be opened: left out; a driver whose file is not installed: nothing for it.

use std::path::{Path, PathBuf};

/// Where Mesa and the others put their driver files (the loader's own list of places).
pub const ICD_DIRS: [&str; 3] = ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d", "/usr/local/share/vulkan/icd.d"];

/// The driver files for a kernel driver: the start of each file's name before ".", as Mesa and
/// NVIDIA name them (intel_icd.x86_64.json).
pub fn files_for(driver: &str) -> &'static [&'static str] {
    match driver {
        "i915" | "xe" => &["intel_icd", "intel_hasvk_icd"],
        "amdgpu" | "radeon" => &["radeon_icd"],
        "nouveau" => &["nouveau_icd"],
        "nvidia-drm" | "nvidia" => &["nvidia_icd"],
        "virtio_gpu" => &["virtio_icd"],
        "msm" => &["freedreno_icd"],
        "panfrost" | "panthor" => &["panfrost_icd"],
        "v3d" | "vc4" => &["broadcom_icd"],
        "asahi" => &["asahi_icd"],
        "powervr" => &["powervr_mesa_icd"],
        _ => &[],
    }
}

/// Of `installed` (the files in the driver folders), those for `drivers`, each once, in order.
pub fn pick(drivers: &[String], installed: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![];
    for d in drivers {
        for start in files_for(d) {
            for f in installed {
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if name.strip_prefix(start).is_some_and(|rest| rest.starts_with('.')) && name.ends_with(".json") && !out.contains(f) {
                    out.push(f.clone());
                }
            }
        }
    }
    out
}

/// What to do before Vulkan starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load {
    /// The loader left as it is (the person chose, or `PHAI_GPU=any`).
    AsIs,
    /// Only these driver files.
    Only(Vec<PathBuf>),
    /// No card Vulkan can use: Vulkan not started at all.
    Nothing,
}

/// The choice by what is set and found (a pure function: the tests give it everything).
pub fn choose(set: bool, any: bool, drivers: &[String], installed: &[PathBuf]) -> Load {
    if set || any {
        return Load::AsIs;
    }
    match pick(drivers, installed) {
        v if v.is_empty() => Load::Nothing,
        v => Load::Only(v),
    }
}

#[cfg(target_os = "linux")]
mod sys {
    use std::os::unix::io::AsRawFd;

    /// struct drm_version (drm.h), as phai-drm's.
    #[repr(C)]
    #[derive(Default)]
    struct Version {
        major: i32,
        minor: i32,
        patch: i32,
        name_len: u64,
        name: u64,
        date_len: u64,
        date: u64,
        desc_len: u64,
        desc: u64,
    }

    /// DRM_IOCTL_VERSION: _IOWR('d', 0x00, struct drm_version).
    const VERSION: u64 = (3 << 30) | ((std::mem::size_of::<Version>() as u64) << 16) | ((b'd' as u64) << 8);

    extern "C" {
        fn ioctl(fd: i32, req: u64, arg: *mut u8) -> i32;
    }

    /// The kernel's name for the driver of the card at `node`.
    pub fn driver_name(node: &std::path::Path) -> Option<String> {
        let f = std::fs::OpenOptions::new().read(true).write(true).open(node).ok()?;
        let mut name = [0u8; 64];
        let mut v = Version { name_len: name.len() as u64, name: name.as_mut_ptr() as u64, ..Default::default() };
        // SAFETY: a #[repr(C)] drm_version of the size in VERSION; its name points into `name`,
        // which outlives the call, and its length says how much the kernel may write
        let r = unsafe { ioctl(f.as_raw_fd(), VERSION, &mut v as *mut Version as *mut u8) };
        if r != 0 {
            return None;
        }
        let n = (v.name_len as usize).min(name.len());
        Some(String::from_utf8_lossy(&name[..n]).trim_end_matches('\0').to_string())
    }
}

/// The kernel's driver of each card that draws (render nodes, /dev/dri/renderD*), each once.
#[cfg(target_os = "linux")]
pub fn drivers() -> Vec<String> {
    let mut nodes: Vec<PathBuf> = std::fs::read_dir("/dev/dri").into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("renderD"))).collect();
    nodes.sort();
    let mut out: Vec<String> = vec![];
    for n in nodes {
        if let Some(d) = sys::driver_name(&n) {
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

/// The driver files installed.
pub fn installed(dirs: &[&str]) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = dirs.iter().flat_map(|d| std::fs::read_dir(Path::new(d)).into_iter().flatten().flatten().map(|e| e.path())).collect();
    v.sort();
    v
}

/// Decided once for the process, and the loader told before the first Vulkan instance: false when
/// Vulkan should not start at all.
#[cfg(target_os = "linux")]
pub fn prepare() -> bool {
    static DONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DONE.get_or_init(|| {
        let set = std::env::var_os("VK_DRIVER_FILES").is_some() || std::env::var_os("VK_ICD_FILENAMES").is_some();
        let any = std::env::var("PHAI_GPU").is_ok_and(|w| w.eq_ignore_ascii_case("any"));
        match choose(set, any, &drivers(), &installed(&ICD_DIRS)) {
            Load::AsIs => true,
            Load::Nothing => false,
            Load::Only(files) => {
                let list = files.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join(":");
                // read by the loader at the first vkCreateInstance, which comes after this; the
                // program's other threads do not read these names
                std::env::set_var("VK_DRIVER_FILES", &list);
                std::env::set_var("VK_ICD_FILENAMES", &list);
                true
            }
        }
    })
}

/// Elsewhere (Windows, macOS) the system's own way: nothing to choose.
#[cfg(not(target_os = "linux"))]
pub fn prepare() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Vec<PathBuf> {
        v.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn only_the_card_s_own_driver() {
        let inst = p(&["/usr/share/vulkan/icd.d/intel_hasvk_icd.x86_64.json", "/usr/share/vulkan/icd.d/intel_icd.x86_64.json", "/usr/share/vulkan/icd.d/radeon_icd.x86_64.json", "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json"]);
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        // QEMU: virtio_gpu with no venus driver installed: Vulkan not started (no LLVM)
        assert_eq!(choose(false, false, &s(&["virtio_gpu"]), &inst), Load::Nothing);
        assert_eq!(choose(false, false, &[], &inst), Load::Nothing, "no card");
        assert_eq!(choose(false, false, &s(&["bochs-drm", "simpledrm"]), &inst), Load::Nothing);
        // Intel: its two, never AMD's
        assert_eq!(choose(false, false, &s(&["i915"]), &inst), Load::Only(p(&["/usr/share/vulkan/icd.d/intel_icd.x86_64.json", "/usr/share/vulkan/icd.d/intel_hasvk_icd.x86_64.json"])));
        // a laptop's two cards
        assert_eq!(choose(false, false, &s(&["i915", "amdgpu"]), &inst), Load::Only(p(&["/usr/share/vulkan/icd.d/intel_icd.x86_64.json", "/usr/share/vulkan/icd.d/intel_hasvk_icd.x86_64.json", "/usr/share/vulkan/icd.d/radeon_icd.x86_64.json"])));
        // the person's choice, or PHAI_GPU=any: as it is
        assert_eq!(choose(true, false, &s(&["i915"]), &inst), Load::AsIs);
        assert_eq!(choose(false, true, &[], &inst), Load::AsIs);
        // "intel_icd" never takes "intel_icdx..." or a file that is not .json
        assert!(pick(&s(&["i915"]), &p(&["/x/intel_icdx.json", "/x/intel_icd.x86_64.txt"])).is_empty());
    }
}
