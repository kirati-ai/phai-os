//! The Wayland protocol as tables, generated at build time from desktop/protocol/*.xml (build.rs):
//! every interface with its version, requests, events (their arguments as [`ArgType`] signatures
//! for `encode`/`decode`) and enums; and a module per interface with its opcodes as constants
//! (`wl_display::GET_REGISTRY`, `wl_display::event::ERROR`, `wl_shm::format::XRGB8888`).

#![allow(non_upper_case_globals, dead_code)]

use crate::ArgType;

#[derive(Debug)]
pub struct ArgDesc {
    pub name: &'static str,
    pub ty: ArgType,
    /// The interface of an object or new_id argument, when the protocol names it.
    pub interface: Option<&'static str>,
}

#[derive(Debug)]
pub struct MessageDesc {
    pub name: &'static str,
    pub since: u32,
    pub destructor: bool,
    pub args: &'static [ArgDesc],
}

impl MessageDesc {
    /// The signature for [`crate::encode`] and [`crate::decode`].
    pub fn signature(&self) -> Vec<ArgType> {
        self.args.iter().map(|a| a.ty).collect()
    }
}

#[derive(Debug)]
pub struct EnumDesc {
    pub name: &'static str,
    pub bitfield: bool,
    pub entries: &'static [(&'static str, u32)],
}

#[derive(Debug)]
pub struct Interface {
    pub name: &'static str,
    pub version: u32,
    pub requests: &'static [MessageDesc],
    pub events: &'static [MessageDesc],
    pub enums: &'static [EnumDesc],
}

include!(concat!(env!("OUT_DIR"), "/protocol.rs"));

/// The interface called `name`.
pub fn interface(name: &str) -> Option<&'static Interface> {
    INTERFACES.iter().find(|i| i.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_core_interfaces() {
        // 23 in wayland.xml, 5 in xdg-shell.xml, 26 in the 11 files from wayland-protocols, 2 of Phai's own file for GTK
        assert_eq!(INTERFACES.len(), 56);
        for name in ["wp_viewporter", "zwp_linux_dmabuf_v1", "zxdg_decoration_manager_v1", "zwp_text_input_manager_v3", "zwp_primary_selection_device_manager_v1", "xdg_activation_v1", "wp_cursor_shape_manager_v1", "wp_fractional_scale_manager_v1"] {
            assert!(interface(name).is_some(), "{name}");
        }
        let d = interface("wl_display").unwrap();
        assert_eq!((d.requests[0].name, d.requests[1].name), ("sync", "get_registry"));
        assert_eq!((wl_display::SYNC, wl_display::GET_REGISTRY, wl_display::event::ERROR, wl_display::event::DELETE_ID), (0, 1, 0, 1));
        assert_eq!(wl_display::error::INVALID_OBJECT, 0);
        assert!(interface("xdg_wm_base").is_some() && interface("xdg_toplevel").is_some());
    }

    #[test]
    fn bind_sends_the_interface_first() {
        // wl_registry.bind(name: uint, id: new_id) with no interface: the wire carries
        // name, interface (string), version (uint), id
        let bind = &interface("wl_registry").unwrap().requests[wl_registry::BIND as usize];
        assert_eq!(bind.signature(), vec![ArgType::Uint, ArgType::String { nullable: false }, ArgType::Uint, ArgType::NewId]);
        let create = &interface("wl_compositor").unwrap().requests[wl_compositor::CREATE_SURFACE as usize];
        assert_eq!(create.args[0].interface, Some("wl_surface"));
    }

    #[test]
    fn enums_and_fds() {
        assert_eq!((wl_shm::format::ARGB8888, wl_shm::format::XRGB8888), (0, 1));
        let pool = &interface("wl_shm").unwrap().requests[wl_shm::CREATE_POOL as usize];
        assert_eq!(pool.signature(), vec![ArgType::NewId, ArgType::Fd, ArgType::Int]);
        let attach = &interface("wl_surface").unwrap().requests[wl_surface::ATTACH as usize];
        assert_eq!(attach.args[0].ty, ArgType::Object { nullable: true }, "a buffer may be null");
        assert!(interface("wl_surface").unwrap().requests[wl_surface::DESTROY as usize].destructor);
    }
}
