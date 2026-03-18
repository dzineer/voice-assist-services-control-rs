/// Generate a 44x44 RGBA icon: monitor with gear/cog inside.
/// Uses WHITE on TRANSPARENT for macOS menu bar template-style rendering.
/// 44x44 is the native @2x size for macOS 22pt menu bar icons.
pub fn generate_server_icon() -> (Vec<u8>, u32, u32) {
    let size: u32 = 44;
    let mut pixels = vec![0u8; (size * size * 4) as usize];

    // White with full opacity — macOS will adapt for light/dark mode
    let white = [255u8, 255, 255, 255];
    // Slightly dimmer for interior details
    let gray = [200u8, 200, 200, 255];

    let set = |pixels: &mut Vec<u8>, x: i32, y: i32, color: [u8; 4]| {
        if x >= 0 && x < size as i32 && y >= 0 && y < size as i32 {
            let i = ((y as u32 * size + x as u32) * 4) as usize;
            pixels[i..i + 4].copy_from_slice(&color);
        }
    };

    let fill_rect = |pixels: &mut Vec<u8>, x1: i32, y1: i32, x2: i32, y2: i32, color: [u8; 4]| {
        for y in y1..=y2 {
            for x in x1..=x2 {
                set(pixels, x, y, color);
            }
        }
    };

    // --- Monitor frame (2px thick) ---
    for t in 0..2 {
        for x in (1 + t)..=(42 - t) {
            set(&mut pixels, x, 0 + t, white);
            set(&mut pixels, x, 29 - t, white);
        }
        for y in (0 + t)..=(29 - t) {
            set(&mut pixels, 1 + t, y, white);
            set(&mut pixels, 42 - t, y, white);
        }
    }

    // Stand neck
    fill_rect(&mut pixels, 17, 30, 26, 35, white);

    // Stand base
    fill_rect(&mut pixels, 10, 36, 33, 39, white);

    // --- Gear/cog centered in screen ---
    let cx: i32 = 22;
    let cy: i32 = 15;

    // Outer gear ring
    for y in -11i32..=11 {
        for x in -11i32..=11 {
            let d = x * x + y * y;
            if d <= 100 && d >= 25 {
                set(&mut pixels, cx + x, cy + y, gray);
            }
        }
    }

    // 8 gear teeth
    let tooth_positions: [(i32, i32); 8] = [
        (0, -10), (7, -7), (10, 0), (7, 7),
        (0, 10), (-7, 7), (-10, 0), (-7, -7),
    ];
    for &(dx, dy) in &tooth_positions {
        let tx = cx + dx;
        let ty = cy + dy;
        fill_rect(&mut pixels, tx - 2, ty - 2, tx + 2, ty + 2, gray);
    }

    // Inner hole (transparent center)
    for y in -3i32..=3 {
        for x in -3i32..=3 {
            if x * x + y * y <= 9 {
                set(&mut pixels, cx + x, cy + y, [0, 0, 0, 0]);
            }
        }
    }

    // Center dot
    for y in -1i32..=1 {
        for x in -1i32..=1 {
            if x * x + y * y <= 1 {
                set(&mut pixels, cx + x, cy + y, white);
            }
        }
    }

    (pixels, size, size)
}

/// Convert icon data to tray_icon::Icon
pub fn create_tray_icon() -> tray_icon::Icon {
    let (data, w, h) = generate_server_icon();
    tray_icon::Icon::from_rgba(data, w, h).expect("Failed to create tray icon")
}

/// Convert icon data to eframe IconData
pub fn create_window_icon() -> eframe::egui::IconData {
    let (data, w, h) = generate_server_icon();
    eframe::egui::IconData {
        rgba: data,
        width: w,
        height: h,
    }
}
