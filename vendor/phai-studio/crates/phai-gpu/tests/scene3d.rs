use phai_gpu::scene3d::{self, GpuDraw, GpuScene, GpuVertex};

fn identity() -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

#[test]
fn gpu_scene3d_renders_green_quad_when_card_available() {
    let scene = GpuScene {
        width: 32,
        height: 32,
        background: [0.0, 0.0, 0.0, 1.0],
        ambient: [1.0, 1.0, 1.0, 1.0],
        light_dir: [0.0, 0.0, -1.0, 0.0],
        light_color: [1.0, 1.0, 1.0, 0.0],
        eye: [0.0, 0.0, 1.0, 1.0],
        draws: vec![GpuDraw {
            vertices: vec![
                GpuVertex { pos: [-0.8, -0.8, 0.2], normal: [0.0, 0.0, 1.0], uv: [0.0, 1.0] },
                GpuVertex { pos: [0.8, -0.8, 0.2], normal: [0.0, 0.0, 1.0], uv: [1.0, 1.0] },
                GpuVertex { pos: [0.8, 0.8, 0.2], normal: [0.0, 0.0, 1.0], uv: [1.0, 0.0] },
                GpuVertex { pos: [-0.8, 0.8, 0.2], normal: [0.0, 0.0, 1.0], uv: [0.0, 0.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            mvp: identity(),
            model: identity(),
            base_color: [0.0, 1.0, 0.0, 1.0],
            texture: None,
        }],
    };
    if let Some(rgba) = scene3d::draw(&scene) {
        assert_eq!(rgba.len(), 32 * 32 * 4);
        let i = (16 * 32 + 16) * 4;
        assert_eq!(&rgba[i..i + 4], &[0, 255, 0, 255]);
        // Corner outside quad stays black
        assert_eq!(&rgba[0..4], &[0, 0, 0, 255]);
    } else {
        eprintln!("no GPU card available — skipping hardware check");
    }
}
