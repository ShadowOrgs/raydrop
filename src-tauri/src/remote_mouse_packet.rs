//! Pure mouse packet planning, shared with the standalone regression harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MousePacket {
    pub x: i32,
    pub y: i32,
    pub flags: u32,
    pub data: u32,
}

pub fn desktop_bounds(displays: &[(i32, i32, i32, i32)]) -> Result<(i32, i32, i32, i32), String> {
    if displays.is_empty() || displays.iter().any(|d| d.2 <= 0 || d.3 <= 0) {
        return Err("No valid physical display geometry".into());
    }
    let left = displays.iter().map(|d| i64::from(d.0)).min().unwrap();
    let top = displays.iter().map(|d| i64::from(d.1)).min().unwrap();
    let right = displays.iter().map(|d| i64::from(d.0) + i64::from(d.2)).max().unwrap();
    let bottom = displays.iter().map(|d| i64::from(d.1) + i64::from(d.3)).max().unwrap();
    Ok((left as i32, top as i32, (right - left).try_into().map_err(|_| "Display width overflow")?,
        (bottom - top).try_into().map_err(|_| "Display height overflow")?))
}

pub fn absolute_move(
    target: (i32, i32, i32, i32),
    desktop: (i32, i32, i32, i32),
    x: f32,
    y: f32,
) -> Result<MousePacket, String> {
    let (tx, ty, tw, th) = target;
    let (vx, vy, vw, vh) = desktop;
    if !x.is_finite() || !y.is_finite() || tw <= 0 || th <= 0 || vw <= 0 || vh <= 0 {
        return Err("Invalid remote pointer geometry".into());
    }
    if i64::from(tx) < i64::from(vx) || i64::from(ty) < i64::from(vy)
        || i64::from(tx) + i64::from(tw) > i64::from(vx) + i64::from(vw)
        || i64::from(ty) + i64::from(th) > i64::from(vy) + i64::from(vh) {
        return Err("Selected display geometry changed; select the display again".into());
    }
    // Address pixel centres in the 16-bit SendInput virtual-desktop space.
    let axis = |origin: i32, size: i32, virtual_origin: i32, virtual_size: i32, value: f32| {
        let pixel = i64::from(origin) + (value.clamp(0., 1.) as f64 * f64::from(size - 1)).round() as i64;
        let offset = (pixel - i64::from(virtual_origin)).clamp(0, i64::from(virtual_size) - 1);
        (((offset * 65536 + 32768) / i64::from(virtual_size)).clamp(0, 65535)) as i32
    };
    Ok(MousePacket {
        x: axis(tx, tw, vx, vw, x), y: axis(ty, th, vy, vh, y),
        flags: 0x0001 | 0x8000 | 0x4000, // MOVE | ABSOLUTE | VIRTUALDESK
        data: 0,
    })
}

pub fn button_packets(button: &str, action: &str, position: Option<Result<MousePacket, String>>) -> Result<Vec<MousePacket>, String> {
    let (down, up) = match button {
        "left" | "0" => (0x0002, 0x0004), "right" | "2" => (0x0008, 0x0010),
        "middle" | "1" => (0x0020, 0x0040), _ => return Err("Unsupported mouse button".into()),
    };
    let flags: &[u32] = match action { "down" => &[down], "up" => &[up],
        "click" => &[down, up], _ => return Err("Unsupported mouse action".into()) };
    let mut packets = Vec::with_capacity(3);
    if let Some(position) = position {
        match position {
            Ok(position) => packets.push(position),
            Err(_) if action == "up" => (), // Never strand a held button because positioning failed.
            Err(error) => return Err(error),
        }
    }
    packets.extend(flags.iter().map(|&flags| MousePacket { x: 0, y: 0, flags, data: 0 }));
    Ok(packets)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_is_derived_from_the_same_monitor_rectangles_as_the_target() {
        assert_eq!(desktop_bounds(&[(-2560, 0, 2560, 1440), (0, 0, 3840, 2160)]).unwrap(), (-2560, 0, 6400, 2160));
        assert!(desktop_bounds(&[]).is_err());
    }
    #[test]
    fn virtual_desktop_mapping_round_trips_pixel_centres() {
        let desktop = (-2560, -1080, 6400, 3240);
        let target = (-2560, 0, 2560, 1440);
        for (x, y) in [(0.,0.), (0.5,0.5), (1.,1.)] {
            let p = absolute_move(target, desktop, x, y).unwrap();
            let decoded_x = (i64::from(p.x) * i64::from(desktop.2) / 65536) as i32 + desktop.0;
            let decoded_y = (i64::from(p.y) * i64::from(desktop.3) / 65536) as i32 + desktop.1;
            assert_eq!(decoded_x, target.0 + (x as f64 * f64::from(target.2-1)).round() as i32);
            assert_eq!(decoded_y, target.1 + (y as f64 * f64::from(target.3-1)).round() as i32);
            assert_eq!(p.flags, 0xc001);
        }
    }
    #[test]
    fn click_position_and_transitions_are_one_ordered_batch() {
        let position = absolute_move((0,0,1920,1080), (0,0,1920,1080), 0.5, 0.5).unwrap();
        let batch = button_packets("left", "click", Some(Ok(position))).unwrap();
        assert_eq!(batch.iter().map(|p| p.flags).collect::<Vec<_>>(), [0xc001, 2, 4]);
        assert_eq!(batch[0], position);
    }
    #[test]
    fn invalid_coordinates_block_presses_but_never_block_releases() {
        let invalid = || absolute_move((0,0,1920,1080), (0,0,1920,1080), f32::NAN, 0.5);
        assert!(button_packets("left", "down", Some(invalid())).is_err());
        let release = button_packets("left", "up", Some(invalid())).unwrap();
        assert_eq!(release.len(), 1);
        assert_eq!(release[0].flags, 4);
        assert!(absolute_move((0,0,0,1), (0,0,1,1), 0.,0.).is_err());
        assert!(absolute_move((-1920,0,1920,1080), (0,0,1920,1080), 0.,0.).is_err());
    }
}
