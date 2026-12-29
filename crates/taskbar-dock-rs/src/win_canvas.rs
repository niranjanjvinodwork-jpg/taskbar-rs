//! Pure-Rust premultiplied BGRA canvas renderer for smooth, anti-aliased
//! dock pills, soft drop shadows, bilinear-scaled native Windows 11 icons,
//! and crisp vector tray icons (Start, Wi-Fi, Volume, Battery, Bell).

#[derive(Debug, Clone)]
pub struct IconBitmap {
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA pixels (`0xAARRGGBB` in little-endian u32).
    pub pixels: Vec<u32>,
}

impl IconBitmap {
    pub fn empty(size: u32) -> Self {
        Self {
            width: size,
            height: size,
            pixels: vec![0; (size * size) as usize],
        }
    }
}

pub struct Canvas {
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA pixels (`0xAARRGGBB` on little-endian Windows DIB).
    pub pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width as usize).saturating_mul(height as usize)],
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if self.width != width || self.height != height {
            self.width = width;
            self.height = height;
            self.pixels
                .resize((width as usize).saturating_mul(height as usize), 0);
        }
    }

    pub fn clear(&mut self) {
        self.pixels.fill(0);
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, b: u8, g: u8, r: u8, a: u8) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || a == 0 {
            return;
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        let src_a = a as f32 / 255.0;
        let inv_a = 1.0 - src_a;

        let dst = self.pixels[idx];
        let dst_b = (dst & 0xFF) as f32;
        let dst_g = ((dst >> 8) & 0xFF) as f32;
        let dst_r = ((dst >> 16) & 0xFF) as f32;
        let dst_a = ((dst >> 24) & 0xFF) as f32;

        // Premultiplied source-over compositing.
        let out_b = (b as f32 * src_a + dst_b * inv_a).clamp(0.0, 255.0) as u32;
        let out_g = (g as f32 * src_a + dst_g * inv_a).clamp(0.0, 255.0) as u32;
        let out_r = (r as f32 * src_a + dst_r * inv_a).clamp(0.0, 255.0) as u32;
        let out_a = (a as f32 + dst_a * inv_a).clamp(0.0, 255.0) as u32;

        self.pixels[idx] = (out_a << 24) | (out_r << 16) | (out_g << 8) | out_b;
    }

    #[inline]
    fn blend_premul(&mut self, x: i32, y: i32, pb: f32, pg: f32, pr: f32, pa: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || pa <= 0.001 {
            return;
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        let inv_a = 1.0 - (pa / 255.0).clamp(0.0, 1.0);

        let dst = self.pixels[idx];
        let dst_b = (dst & 0xFF) as f32;
        let dst_g = ((dst >> 8) & 0xFF) as f32;
        let dst_r = ((dst >> 16) & 0xFF) as f32;
        let dst_a = ((dst >> 24) & 0xFF) as f32;

        let out_b = (pb + dst_b * inv_a).clamp(0.0, 255.0) as u32;
        let out_g = (pg + dst_g * inv_a).clamp(0.0, 255.0) as u32;
        let out_r = (pr + dst_r * inv_a).clamp(0.0, 255.0) as u32;
        let out_a = (pa + dst_a * inv_a).clamp(0.0, 255.0) as u32;

        self.pixels[idx] = (out_a << 24) | (out_r << 16) | (out_g << 8) | out_b;
    }

    /// Signed distance to a rounded rectangle centered at `(cx, cy)`.
    #[inline]
    fn rounded_rect_sdf(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
        let qx = (px - cx).abs() - hw + r;
        let qy = (py - cy).abs() - hh + r;
        let out_x = qx.max(0.0);
        let out_y = qy.max(0.0);
        (out_x * out_x + out_y * out_y).sqrt() + qx.max(qy).min(0.0) - r
    }

    /// Soft shadow underneath a floating glass pill.
    pub fn draw_pill_shadow(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, spread: f32) {
        let r = radius.min(w * 0.5).min(h * 0.5);
        let cx = x + w * 0.5;
        let cy = y + h * 0.5 + 3.0;
        let hw = w * 0.5;
        let hh = h * 0.5;

        let min_x = (x - spread).floor().max(0.0) as i32;
        let max_x = (x + w + spread).ceil().min(self.width as f32) as i32;
        let min_y = (y - spread + 2.0).floor().max(0.0) as i32;
        let max_y = (y + h + spread + 4.0).ceil().min(self.height as f32) as i32;

        for py in min_y..max_y {
            for px in min_x..max_x {
                let d = Self::rounded_rect_sdf(px as f32 + 0.5, py as f32 + 0.5, cx, cy, hw, hh, r);
                if d < spread {
                    let norm = ((spread - d) / spread).clamp(0.0, 1.0);
                    let a = (norm * norm * 92.0) as u8;
                    self.blend_pixel(px, py, 0, 0, 0, a);
                }
            }
        }
    }

    /// Anti-aliased translucent glass pill with crisp 1px border and subtle top highlight.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_glass_pill(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        fill_rgba: (u8, u8, u8, u8),
        border_rgba: (u8, u8, u8, u8),
    ) {
        let r = radius.min(w * 0.5).min(h * 0.5);
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let hw = w * 0.5;
        let hh = h * 0.5;

        let min_x = (x - 2.0).floor().max(0.0) as i32;
        let max_x = (x + w + 2.0).ceil().min(self.width as f32) as i32;
        let min_y = (y - 2.0).floor().max(0.0) as i32;
        let max_y = (y + h + 2.0).ceil().min(self.height as f32) as i32;

        for py in min_y..max_y {
            let fy = py as f32 + 0.5;
            // Subtle vertical sheen brighter near the top edge.
            let t = ((fy - y) / h.max(1.0)).clamp(0.0, 1.0);
            let highlight = (1.0 - t) * 14.0;
            for px in min_x..max_x {
                let d = Self::rounded_rect_sdf(px as f32 + 0.5, fy, cx, cy, hw, hh, r);
                if d < 1.0 {
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        let fr = (fill_rgba.0 as f32 + highlight).min(255.0) as u8;
                        let fg = (fill_rgba.1 as f32 + highlight).min(255.0) as u8;
                        let fb = (fill_rgba.2 as f32 + highlight).min(255.0) as u8;
                        let fa = (fill_rgba.3 as f32 * cov) as u8;
                        self.blend_pixel(px, py, fb, fg, fr, fa);
                    }
                    // 1px outer crisp border ring.
                    let ring = (1.0 - (d + 0.5).abs()).clamp(0.0, 1.0);
                    if ring > 0.0 {
                        let ba = (border_rgba.3 as f32 * ring) as u8;
                        self.blend_pixel(px, py, border_rgba.2, border_rgba.1, border_rgba.0, ba);
                    }
                }
            }
        }
    }

    /// Filled anti-aliased rounded pill/dot (for active app indicators & separators).
    pub fn draw_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        rgba: (u8, u8, u8, u8),
    ) {
        let r = radius.min(w * 0.5).min(h * 0.5);
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let hw = w * 0.5;
        let hh = h * 0.5;

        let min_x = (x - 1.5).floor().max(0.0) as i32;
        let max_x = (x + w + 1.5).ceil().min(self.width as f32) as i32;
        let min_y = (y - 1.5).floor().max(0.0) as i32;
        let max_y = (y + h + 1.5).ceil().min(self.height as f32) as i32;

        for py in min_y..max_y {
            for px in min_x..max_x {
                let d = Self::rounded_rect_sdf(px as f32 + 0.5, py as f32 + 0.5, cx, cy, hw, hh, r);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let a = (rgba.3 as f32 * cov) as u8;
                    self.blend_pixel(px, py, rgba.2, rgba.1, rgba.0, a);
                }
            }
        }
    }

    /// Draw an exact native Windows 11 `IconBitmap` with smooth bilinear filtering.
    pub fn blit_icon_bilinear(
        &mut self,
        icon: &IconBitmap,
        dst_x: f32,
        dst_y: f32,
        dst_w: f32,
        dst_h: f32,
    ) {
        let Some(needed) = icon.width.checked_mul(icon.height) else {
            return;
        };
        if icon.width == 0
            || icon.height == 0
            || dst_w <= 0.0
            || dst_h <= 0.0
            || icon.pixels.len() < needed as usize
        {
            return;
        }
        let sw = icon.width as i32;
        let sh = icon.height as i32;

        let min_x = dst_x.floor().max(0.0) as i32;
        let max_x = (dst_x + dst_w).ceil().min(self.width as f32) as i32;
        let min_y = dst_y.floor().max(0.0) as i32;
        let max_y = (dst_y + dst_h).ceil().min(self.height as f32) as i32;

        let scale_x = icon.width as f32 / dst_w;
        let scale_y = icon.height as f32 / dst_h;

        let sample = |ix: i32, iy: i32| -> (f32, f32, f32, f32) {
            let cx = ix.clamp(0, sw - 1) as usize;
            let cy = iy.clamp(0, sh - 1) as usize;
            let p = icon.pixels[cy * icon.width as usize + cx];
            (
                (p & 0xFF) as f32,
                ((p >> 8) & 0xFF) as f32,
                ((p >> 16) & 0xFF) as f32,
                ((p >> 24) & 0xFF) as f32,
            )
        };

        for py in min_y..max_y {
            let sy = (py as f32 + 0.5 - dst_y) * scale_y - 0.5;
            let iy = sy.floor() as i32;
            let fy = sy - iy as f32;
            for px in min_x..max_x {
                let sx = (px as f32 + 0.5 - dst_x) * scale_x - 0.5;
                let ix = sx.floor() as i32;
                let fx = sx - ix as f32;

                let p00 = sample(ix, iy);
                let p10 = sample(ix + 1, iy);
                let p01 = sample(ix, iy + 1);
                let p11 = sample(ix + 1, iy + 1);

                let w00 = (1.0 - fx) * (1.0 - fy);
                let w10 = fx * (1.0 - fy);
                let w01 = (1.0 - fx) * fy;
                let w11 = fx * fy;

                let pb = p00.0 * w00 + p10.0 * w10 + p01.0 * w01 + p11.0 * w11;
                let pg = p00.1 * w00 + p10.1 * w10 + p01.1 * w01 + p11.1 * w11;
                let pr = p00.2 * w00 + p10.2 * w10 + p01.2 * w01 + p11.2 * w11;
                let pa = p00.3 * w00 + p10.3 * w10 + p01.3 * w01 + p11.3 * w11;

                self.blend_premul(px, py, pb, pg, pr, pa);
            }
        }
    }

    /// Draw the crisp Windows 11 4-tile Start icon with a smooth diagonal Fluent gradient.
    pub fn draw_start_logo(&mut self, x: f32, y: f32, size: f32) {
        let gap = (size * 0.085).max(1.5);
        let tile = (size - gap) * 0.5;
        let r = (size * 0.075).max(1.5);
        let rects = [
            (x, y),
            (x + tile + gap, y),
            (x, y + tile + gap),
            (x + tile + gap, y + tile + gap),
        ];
        for (rx, ry) in rects {
            let hw = tile * 0.5;
            let hh = tile * 0.5;
            let cx = rx + hw;
            let cy = ry + hh;
            let min_x = (rx - 1.5).floor().max(0.0) as i32;
            let max_x = (rx + tile + 1.5).ceil().min(self.width as f32) as i32;
            let min_y = (ry - 1.5).floor().max(0.0) as i32;
            let max_y = (ry + tile + 1.5).ceil().min(self.height as f32) as i32;
            for py in min_y..max_y {
                for px in min_x..max_x {
                    let fx = px as f32 + 0.5;
                    let fy = py as f32 + 0.5;
                    let d = Self::rounded_rect_sdf(fx, fy, cx, cy, hw, hh, r.min(hw).min(hh));
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        let tx = ((fx - x) / size.max(1.0)).clamp(0.0, 1.0);
                        let ty = ((fy - y) / size.max(1.0)).clamp(0.0, 1.0);
                        let t = (tx * 0.5 + ty * 0.5).clamp(0.0, 1.0);
                        let cr = (110.0 + (0.0 - 110.0) * t) as u8;
                        let cg = (212.0 + (120.0 - 212.0) * t) as u8;
                        let cb = (255.0 + (212.0 - 255.0) * t) as u8;
                        let ca = (255.0 * cov) as u8;
                        self.blend_pixel(px, py, cb, cg, cr, ca);
                    }
                }
            }
        }
    }

    /// Draw a crisp Dell Update fallback icon (blue square with white downward arrow and gear)
    /// used only if Windows doesn't return the native app bitmap.
    pub fn draw_dell_update_icon(&mut self, x: f32, y: f32, size: f32) {
        let r = (size * 0.14).max(2.0);
        // Blue square tile
        self.draw_rounded_rect(x, y, size, size, r, (10, 146, 240, 255));
        let white = (255, 255, 255, 255);
        // Downward arrow shaft (left-center)
        let ax = x + size * 0.28;
        let aw = size * 0.24;
        self.draw_rounded_rect(ax, y + size * 0.18, aw, size * 0.38, 1.0, white);
        // Downward arrow head triangle (approximated cleanly with tapered horizontal bars)
        let head_top = y + size * 0.50;
        let head_h = (size * 0.28).max(4.0) as i32;
        let acx = ax + aw * 0.5;
        for row in 0..head_h {
            let t = row as f32 / head_h as f32;
            let hw = size * 0.22 * (1.0 - t);
            self.draw_rounded_rect(
                acx - hw,
                head_top + row as f32,
                (hw * 2.0).max(1.5),
                1.5,
                0.5,
                white,
            );
        }
        // Hollow interior of shaft for crisp outline look
        self.draw_rounded_rect(
            ax + size * 0.045,
            y + size * 0.225,
            aw - size * 0.09,
            size * 0.30,
            0.5,
            (10, 146, 240, 255),
        );
        // White gear on the right-center
        let gcx = x + size * 0.65;
        let gcy = y + size * 0.56;
        let gr = size * 0.19;
        for i in 0..8 {
            let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
            let tx = gcx + angle.cos() * gr;
            let ty = gcy + angle.sin() * gr;
            let ts = size * 0.09;
            self.draw_rounded_rect(tx - ts * 0.5, ty - ts * 0.5, ts, ts, ts * 0.3, white);
        }
        self.draw_rounded_rect(
            gcx - gr * 0.85,
            gcy - gr * 0.85,
            gr * 1.7,
            gr * 1.7,
            gr * 0.85,
            white,
        );
        // Inner hole of gear
        let hr = gr * 0.40;
        self.draw_rounded_rect(
            gcx - hr,
            gcy - hr,
            hr * 2.0,
            hr * 2.0,
            hr,
            (10, 146, 240, 255),
        );
    }

    /// Draw a crisp dual-pane LiteFiles vector icon (modern dark-slate tile with cyan folder tab & split panes).
    pub fn draw_litefiles_icon(&mut self, x: f32, y: f32, size: f32) {
        let r = (size * 0.20).max(3.0);
        // Outer rounded dark-blue/slate shell with subtle cyan rim.
        self.draw_rounded_rect(x, y, size, size, r, (56, 189, 248, 255));
        let inset = (size * 0.055).max(1.2);
        self.draw_rounded_rect(
            x + inset,
            y + inset,
            size - inset * 2.0,
            size - inset * 2.0,
            (r - inset * 0.5).max(2.0),
            (18, 27, 46, 255),
        );
        // Folder tab header bar at top-left.
        self.draw_rounded_rect(
            x + size * 0.16,
            y + size * 0.17,
            size * 0.34,
            size * 0.14,
            (size * 0.045).max(1.2),
            (56, 189, 248, 255),
        );
        // Left & right dual-pane file panels (representing LiteFiles dual-pane UI).
        let pane_y = y + size * 0.34;
        let pane_h = size * 0.48;
        let pane_w = size * 0.31;
        let pr = (size * 0.06).max(1.5);
        self.draw_rounded_rect(
            x + size * 0.16,
            pane_y,
            pane_w,
            pane_h,
            pr,
            (14, 165, 233, 215),
        );
        self.draw_rounded_rect(
            x + size * 0.53,
            pane_y,
            pane_w,
            pane_h,
            pr,
            (34, 211, 238, 175),
        );
        // Subtle crisp file-row bars inside each pane.
        let bar_h = (size * 0.055).max(1.2);
        let bar_col = (240, 249, 255, 235);
        for row in 0..3 {
            let ry = pane_y + size * (0.10 + row as f32 * 0.125);
            self.draw_rounded_rect(x + size * 0.21, ry, size * 0.21, bar_h, 1.0, bar_col);
            self.draw_rounded_rect(x + size * 0.58, ry, size * 0.21, bar_h, 1.0, bar_col);
        }
    }

    /// Draw a minimal anti-aliased Wi-Fi icon for the Control Center pill.
    pub fn draw_wifi_icon(&mut self, cx: f32, cy: f32, size: f32, rgba: (u8, u8, u8, u8)) {
        // Bottom dot
        self.draw_rounded_rect(cx - 1.5, cy + size * 0.25, 3.0, 3.0, 1.5, rgba);
        // Two curved arcs approximated with ring segment check
        let origin_y = cy + size * 0.34;
        for &(rad, thick) in &[(size * 0.30, 1.5), (size * 0.54, 1.5)] {
            let max_r = rad + thick + 1.0;
            let min_x = (cx - max_r).floor() as i32;
            let max_x = (cx + max_r).ceil() as i32;
            let min_y = (origin_y - max_r).floor() as i32;
            let max_y = (origin_y + 1.0).ceil() as i32;
            for py in min_y..max_y {
                for px in min_x..max_x {
                    let dx = px as f32 + 0.5 - cx;
                    let dy = py as f32 + 0.5 - origin_y;
                    if dy > 0.0 || dx.abs() > (-dy) * 1.15 {
                        continue;
                    }
                    let d = (dx * dx + dy * dy).sqrt();
                    let edge = (thick * 0.5) - (d - rad).abs();
                    let cov = (edge + 0.5).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend_pixel(
                            px,
                            py,
                            rgba.2,
                            rgba.1,
                            rgba.0,
                            (rgba.3 as f32 * cov) as u8,
                        );
                    }
                }
            }
        }
    }

    /// Draw a crisp speaker icon for the Control Center pill.
    pub fn draw_volume_icon(&mut self, x: f32, y: f32, size: f32, rgba: (u8, u8, u8, u8)) {
        // Speaker body
        self.draw_rounded_rect(x, y + size * 0.32, size * 0.34, size * 0.36, 1.0, rgba);
        // Speaker cone
        self.draw_rounded_rect(
            x + size * 0.25,
            y + size * 0.20,
            size * 0.26,
            size * 0.60,
            1.5,
            rgba,
        );
        // Sound wave bar
        self.draw_rounded_rect(
            x + size * 0.68,
            y + size * 0.30,
            1.8,
            size * 0.40,
            0.9,
            rgba,
        );
        self.draw_rounded_rect(
            x + size * 0.88,
            y + size * 0.18,
            1.8,
            size * 0.64,
            0.9,
            rgba,
        );
    }

    /// Draw a crisp battery outline + live fill level for the Control Center pill.
    pub fn draw_battery_icon(&mut self, x: f32, y: f32, w: f32, h: f32, pct: u8, charging: bool) {
        let border = (230u8, 236u8, 245u8, 230u8);
        // Outer shell
        self.draw_rounded_rect(x, y, w, h, 2.5, (230, 236, 245, 70));
        self.draw_rounded_rect(x + 1.0, y + 1.0, w - 2.0, h - 2.0, 2.0, (24, 28, 36, 210));
        // Terminal nub
        self.draw_rounded_rect(x + w + 0.5, y + h * 0.28, 2.0, h * 0.44, 1.0, border);
        // Inner charge bar
        let inner_w = (w - 4.0) * (pct.clamp(0, 100) as f32 / 100.0);
        let fill_color = if charging {
            (74, 222, 128, 255)
        } else if pct <= 20 {
            (248, 113, 113, 255)
        } else {
            (241, 245, 249, 255)
        };
        if inner_w > 0.5 {
            self.draw_rounded_rect(x + 2.0, y + 2.0, inner_w, h - 4.0, 1.2, fill_color);
        }
    }

    /// Draw a crisp notification bell icon for the Notification Center pill.
    pub fn draw_bell_icon(&mut self, cx: f32, cy: f32, size: f32, rgba: (u8, u8, u8, u8)) {
        let s = size;
        // Bell dome
        self.draw_rounded_rect(
            cx - s * 0.30,
            cy - s * 0.34,
            s * 0.60,
            s * 0.56,
            s * 0.28,
            rgba,
        );
        // Bell skirt
        self.draw_rounded_rect(
            cx - s * 0.40,
            cy + s * 0.14,
            s * 0.80,
            s * 0.14,
            s * 0.07,
            rgba,
        );
        // Clapper
        self.draw_rounded_rect(
            cx - s * 0.11,
            cy + s * 0.30,
            s * 0.22,
            s * 0.14,
            s * 0.07,
            rgba,
        );
    }

    /// Draw a crisp anti-aliased upward chevron (`^`) for the System Tray overflow button.
    pub fn draw_chevron_up_icon(&mut self, cx: f32, cy: f32, size: f32, rgba: (u8, u8, u8, u8)) {
        let half_w = size * 0.34;
        let half_h = size * 0.18;
        let stroke = (size * 0.105).max(1.25);
        let p0 = (cx - half_w, cy + half_h);
        let p1 = (cx, cy - half_h);
        let p2 = (cx + half_w, cy + half_h);

        let min_x = (cx - half_w - stroke - 2.0).floor().max(0.0) as i32;
        let max_x = (cx + half_w + stroke + 2.0)
            .ceil()
            .min(self.width as f32 - 1.0) as i32;
        let min_y = (cy - half_h - stroke - 2.0).floor().max(0.0) as i32;
        let max_y = (cy + half_h + stroke + 2.0)
            .ceil()
            .min(self.height as f32 - 1.0) as i32;

        let seg_dist = |px: f32, py: f32, a: (f32, f32), b: (f32, f32)| -> f32 {
            let abx = b.0 - a.0;
            let aby = b.1 - a.1;
            let apx = px - a.0;
            let apy = py - a.1;
            let denom = (abx * abx + aby * aby).max(1e-5);
            let t = ((apx * abx + apy * aby) / denom).clamp(0.0, 1.0);
            let dx = apx - abx * t;
            let dy = apy - aby * t;
            (dx * dx + dy * dy).sqrt()
        };

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let d = seg_dist(x as f32 + 0.5, y as f32 + 0.5, p0, p1).min(seg_dist(
                    x as f32 + 0.5,
                    y as f32 + 0.5,
                    p1,
                    p2,
                ));
                let cov = (stroke * 0.5 + 0.65 - d).clamp(0.0, 1.0);
                if cov > 0.01 {
                    let a = (rgba.3 as f32 * cov).round() as u8;
                    self.blend_pixel(x, y, rgba.2, rgba.1, rgba.0, a);
                }
            }
        }
    }

    /// Draw a crisp rounded plus (`+`) icon for adding an app from File Explorer to the tray.
    pub fn draw_plus_icon(&mut self, cx: f32, cy: f32, size: f32, rgba: (u8, u8, u8, u8)) {
        let arm = size * 0.68;
        let thick = (size * 0.13).max(2.0);
        let r = thick * 0.5;
        // Horizontal bar
        self.draw_rounded_rect(cx - arm * 0.5, cy - thick * 0.5, arm, thick, r, rgba);
        // Vertical bar
        self.draw_rounded_rect(cx - thick * 0.5, cy - arm * 0.5, thick, arm, r, rgba);
    }

    /// Draw a crisp anti-aliased close (`×`) icon for preview card close buttons.
    pub fn draw_close_icon(&mut self, cx: f32, cy: f32, size: f32, rgba: (u8, u8, u8, u8)) {
        let half = size * 0.34;
        let stroke = (size * 0.14).max(1.4);
        let a0 = (cx - half, cy - half);
        let a1 = (cx + half, cy + half);
        let b0 = (cx + half, cy - half);
        let b1 = (cx - half, cy + half);

        let min_x = (cx - half - stroke - 2.0).floor().max(0.0) as i32;
        let max_x = (cx + half + stroke + 2.0)
            .ceil()
            .min(self.width as f32 - 1.0) as i32;
        let min_y = (cy - half - stroke - 2.0).floor().max(0.0) as i32;
        let max_y = (cy + half + stroke + 2.0)
            .ceil()
            .min(self.height as f32 - 1.0) as i32;

        let seg_dist = |px: f32, py: f32, a: (f32, f32), b: (f32, f32)| -> f32 {
            let abx = b.0 - a.0;
            let aby = b.1 - a.1;
            let apx = px - a.0;
            let apy = py - a.1;
            let denom = (abx * abx + aby * aby).max(1e-5);
            let t = ((apx * abx + apy * aby) / denom).clamp(0.0, 1.0);
            let dx = apx - abx * t;
            let dy = apy - aby * t;
            (dx * dx + dy * dy).sqrt()
        };

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let d = seg_dist(px, py, a0, a1).min(seg_dist(px, py, b0, b1));
                let cov = (stroke * 0.5 + 0.65 - d).clamp(0.0, 1.0);
                if cov > 0.01 {
                    let a = (rgba.3 as f32 * cov).round() as u8;
                    self.blend_pixel(x, y, rgba.2, rgba.1, rgba.0, a);
                }
            }
        }
    }

    /// Crisp vector icon for Notch RS (dark capsule notch with subtle emerald indicator & rim).
    pub fn draw_notch_rs_icon(&mut self, x: f32, y: f32, size: f32) {
        let pad = size * 0.08;
        let bg = size - pad * 2.0;
        let r = bg * 0.24;
        self.draw_rounded_rect(x + pad, y + pad, bg, bg, r, (18, 22, 32, 245));
        // Subtle glossy inner rim
        self.draw_rounded_rect(
            x + pad + 1.0,
            y + pad + 1.0,
            bg - 2.0,
            bg * 0.42,
            r * 0.85,
            (255, 255, 255, 24),
        );
        // Dynamic Island / Notch capsule
        let nw = bg * 0.72;
        let nh = bg * 0.28;
        let nx = x + (size - nw) * 0.5;
        let ny = y + pad + bg * 0.18;
        self.draw_rounded_rect(nx, ny, nw, nh, nh * 0.5, (4, 6, 10, 255));
        // Glowing camera / active dot inside notch
        let dr = (nh * 0.28).max(1.8);
        self.draw_rounded_rect(
            nx + nw - nh * 0.52 - dr,
            ny + (nh - dr * 2.0) * 0.5,
            dr * 2.0,
            dr * 2.0,
            dr,
            (56, 224, 152, 255),
        );
        // Bottom subtle glass dock wave line
        let lw = bg * 0.46;
        let lh = (bg * 0.08).max(1.6);
        self.draw_rounded_rect(
            x + (size - lw) * 0.5,
            y + pad + bg * 0.70,
            lw,
            lh,
            lh * 0.5,
            (125, 211, 252, 220),
        );
    }

    /// Crisp vector icon for Taskbar RS (OriginOS 7 Liquid Glass dock pill with 3 luminous tiles).
    pub fn draw_taskbar_rs_icon(&mut self, x: f32, y: f32, size: f32) {
        let pad = size * 0.08;
        let bg = size - pad * 2.0;
        let r = bg * 0.24;
        self.draw_rounded_rect(x + pad, y + pad, bg, bg, r, (28, 72, 118, 245));
        self.draw_rounded_rect(
            x + pad + 1.0,
            y + pad + 1.0,
            bg - 2.0,
            bg * 0.44,
            r * 0.85,
            (255, 255, 255, 42),
        );
        // Glass dock pill near the bottom
        let pw = bg * 0.82;
        let ph = bg * 0.34;
        let px = x + (size - pw) * 0.5;
        let py = y + pad + bg * 0.52;
        self.draw_rounded_rect(px, py, pw, ph, ph * 0.5, (235, 248, 255, 195));
        // 3 mini glowing app dots inside the dock pill
        let ds = ph * 0.48;
        let gap = (pw - ds * 3.0) / 4.0;
        let colors = [
            (56, 189, 248, 255),
            (255, 255, 255, 255),
            (96, 224, 182, 255),
        ];
        for (i, col) in colors.iter().enumerate() {
            let dx = px + gap + i as f32 * (ds + gap);
            let dy = py + (ph - ds) * 0.5;
            self.draw_rounded_rect(dx, dy, ds, ds, ds * 0.32, *col);
        }
    }

    /// Render a Muelle-style glass pill with exact tint, optional 6-stop optical meniscus coating,
    /// top sheen, optional 4.8s shimmer sweep, inner refractive bevel, and outer specular rim.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_muelle_glass_pill(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        palette: &dock_anim_core::MuellePalette,
        hovered: bool,
        shimmer_phase: Option<f32>,
    ) {
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        if !palette.lens {
            let spread = if hovered { 12.0 } else { 9.0 };
            self.draw_pill_shadow(x, y, w, h, radius, spread);
        }

        let min_x = (x - 2.0).floor().max(0.0) as i32;
        let max_x = (x + w + 2.0).ceil().min(self.width as f32 - 1.0) as i32;
        let min_y = (y - 2.0).floor().max(0.0) as i32;
        let max_y = (y + h + 2.0).ceil().min(self.height as f32 - 1.0) as i32;
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let hw = w * 0.5;
        let hh = h * 0.5;
        let r = radius.min(hw).min(hh);

        let hover_boost = if hovered { 18i32 } else { 0 };
        let rim_top = (palette.rim[0] as i32 + hover_boost).min(255) as f32;
        let rim_bottom = (palette.rim[2] as i32 + hover_boost / 2).min(255) as f32;
        let rim_side = (palette.rim[1] as i32 + hover_boost / 2).min(255) as f32;
        let rim_rgb = if hovered && !palette.light {
            (180u8, 224u8, 255u8)
        } else {
            (255u8, 255u8, 255u8)
        };
        let lens_stops = palette.lens_coating();
        let bevel_stops = palette.lens_bevel();
        let sheen_falloff = if palette.lens { 0.14 } else { 0.55 };

        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            let ty = ((fy - y) / h).clamp(0.0, 1.0);
            let lens_col = if palette.lens {
                Some(dock_anim_core::sample_gradient(lens_stops, ty))
            } else {
                None
            };
            let bevel_col = if palette.lens {
                Some(dock_anim_core::sample_gradient(bevel_stops, ty))
            } else {
                None
            };
            let sheen_a = if palette.sheen > 0 && ty < sheen_falloff {
                (palette.sheen as f32 * (1.0 - ty / sheen_falloff)).round() as u8
            } else {
                0
            };

            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let d = Self::rounded_rect_sdf(fx, fy, cx, cy, hw, hh, r);
                let fill_cov = (0.5 - d).clamp(0.0, 1.0);
                if fill_cov <= 0.001 {
                    continue;
                }

                // 1. Base material tint.
                let base_a = (palette.tint.3 as f32 * fill_cov).round() as u8;
                self.blend_pixel(
                    px,
                    py,
                    palette.tint.2,
                    palette.tint.1,
                    palette.tint.0,
                    base_a,
                );

                // 2. Optical meniscus coating (Liquid Glass).
                if let Some(lc) = lens_col {
                    let la = (lc.3 as f32 * fill_cov).round() as u8;
                    if la > 0 {
                        self.blend_pixel(px, py, lc.2, lc.1, lc.0, la);
                    }
                }

                // 3. Top-edge soft sheen.
                if sheen_a > 0 {
                    let sa = (sheen_a as f32 * fill_cov).round() as u8;
                    self.blend_pixel(px, py, 255, 255, 255, sa);
                }

                // 4. Optional soft diagonal shimmer sweep along the dock's long axis.
                if let Some(phase) = shimmer_phase {
                    if palette.sheen > 0 {
                        let tx = ((fx - x) / w).clamp(0.0, 1.0);
                        let band_center = -0.35 + phase * 1.70;
                        let diag = tx + (ty - 0.5) * 0.22;
                        let dist = (diag - band_center).abs();
                        if dist < 0.14 {
                            let peak = ((palette.sheen as u16 * 22) / 64).min(36) as f32;
                            let bell = (1.0 - dist / 0.14).powi(2);
                            let sha = (peak * bell * fill_cov).round() as u8;
                            if sha > 0 {
                                self.blend_pixel(px, py, 255, 255, 255, sha);
                            }
                        }
                    }
                }

                // 5. Inner refractive bevel (1px inset stroke for Liquid Glass physical thickness).
                if let Some(bc) = bevel_col {
                    let bevel_cov = (1.0 - (d + 1.55).abs() / 0.72).clamp(0.0, 1.0) * fill_cov;
                    if bevel_cov > 0.02 && bc.3 > 0 {
                        let ba = (bc.3 as f32 * bevel_cov).round() as u8;
                        self.blend_pixel(px, py, bc.2, bc.1, bc.0, ba);
                    }
                }

                // 6. Outer specular rim (brighter across top edge & corners, softer at bottom).
                let rim_cov = (1.0 - (d + 0.45).abs() / 0.78).clamp(0.0, 1.0);
                if rim_cov > 0.02 {
                    let edge_a = if ty < 0.5 {
                        rim_top + (rim_side - rim_top) * (ty * 2.0)
                    } else {
                        rim_side + (rim_bottom - rim_side) * ((ty - 0.5) * 2.0)
                    };
                    let ra = (edge_a * rim_cov).round().clamp(0.0, 255.0) as u8;
                    self.blend_pixel(px, py, rim_rgb.2, rim_rgb.1, rim_rgb.0, ra);
                }
            }
        }
    }

    /// Draw a crisp 1px rounded vertical glass separator between pinned/running/utility groups.
    pub fn draw_separator(&mut self, x: f32, y: f32, h: f32, rgba: (u8, u8, u8, u8)) {
        self.draw_rounded_rect(x, y, 1.0, h, 0.5, rgba);
    }

    /// Draw a crisp macOS/Windows-inspired Recycle Bin fallback icon showing live empty/full state.
    pub fn draw_recycle_bin_icon(&mut self, x: f32, y: f32, size: f32, empty: bool, light: bool) {
        let s = size;
        // Soft rounded glass backdrop tile so the bin harmonizes with the dock.
        let tile = if light {
            (226, 232, 240, 215)
        } else {
            (46, 56, 74, 215)
        };
        let border = if light {
            (0, 0, 0, 42)
        } else {
            (255, 255, 255, 65)
        };
        self.draw_glass_pill(x, y, s, s, s * 0.24, tile, border);

        let body_x = x + s * 0.24;
        let body_y = y + s * 0.30;
        let body_w = s * 0.52;
        let body_h = s * 0.50;
        let body_col = if light {
            (100, 116, 139, 230)
        } else {
            (196, 212, 232, 225)
        };
        let inner_col = if light {
            (241, 245, 249, 210)
        } else {
            (30, 41, 59, 200)
        };
        let stripe_col = if light {
            (71, 85, 105, 165)
        } else {
            (226, 236, 248, 175)
        };

        // Visible crumpled paper sheet peaking out when the Recycle Bin has items.
        if !empty {
            self.draw_rounded_rect(
                x + s * 0.30,
                y + s * 0.16,
                s * 0.24,
                s * 0.18,
                s * 0.04,
                (248, 250, 252, 245),
            );
            self.draw_rounded_rect(
                x + s * 0.44,
                y + s * 0.19,
                s * 0.22,
                s * 0.15,
                s * 0.04,
                (148, 210, 255, 235),
            );
        }

        // Rim lid.
        self.draw_rounded_rect(
            x + s * 0.20,
            y + s * 0.24,
            s * 0.60,
            s * 0.08,
            s * 0.04,
            body_col,
        );
        // Bin body.
        self.draw_rounded_rect(body_x, body_y, body_w, body_h, s * 0.08, body_col);
        self.draw_rounded_rect(
            body_x + s * 0.05,
            body_y + s * 0.05,
            body_w - s * 0.10,
            body_h - s * 0.10,
            s * 0.05,
            inner_col,
        );
        // Vertical flutes.
        for frac in [0.38_f32, 0.50, 0.62] {
            self.draw_rounded_rect(
                x + s * frac - s * 0.02,
                body_y + s * 0.12,
                s * 0.04,
                body_h - s * 0.24,
                s * 0.02,
                stripe_col,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_pill_renders_non_transparent_pixels() {
        let mut c = Canvas::new(120, 60);
        c.draw_pill_shadow(10.0, 10.0, 100.0, 40.0, 16.0, 6.0);
        c.draw_glass_pill(
            10.0,
            10.0,
            100.0,
            40.0,
            16.0,
            (24, 28, 38, 190),
            (255, 255, 255, 65),
        );
        let center = c.pixels[(30 * 120 + 60) as usize];
        let alpha = (center >> 24) & 0xFF;
        assert!(
            alpha > 150,
            "center pixel should be translucent-opaque glass"
        );
        // Corner far outside pill should stay fully transparent (click-through).
        assert_eq!(c.pixels[0], 0);
    }

    #[test]
    fn muelle_liquid_glass_pill_renders_and_preserves_transparent_corners() {
        let mut c = Canvas::new(160, 72);
        let pal =
            dock_anim_core::MuellePalette::resolve(dock_anim_core::Appearance::LiquidGlass, false);
        c.draw_muelle_glass_pill(12.0, 12.0, 136.0, 48.0, 18.0, &pal, true, Some(0.5));
        let center = c.pixels[36 * 160 + 80];
        let center_a = (center >> 24) & 0xFF;
        assert!(
            center_a > 40 && center_a < 180,
            "glass center should be visibly translucent (got alpha {center_a})"
        );
        assert_eq!(
            c.pixels[0], 0,
            "corner outside pill must remain click-through"
        );
    }

    #[test]
    fn recycle_bin_full_shows_paper_above_lid() {
        let mut empty_c = Canvas::new(64, 64);
        empty_c.draw_recycle_bin_icon(8.0, 8.0, 48.0, true, false);
        let mut full_c = Canvas::new(64, 64);
        full_c.draw_recycle_bin_icon(8.0, 8.0, 48.0, false, false);
        let sample_idx = (8.0 + 48.0 * 0.20) as usize * 64 + (8.0 + 48.0 * 0.36) as usize;
        assert_ne!(
            empty_c.pixels[sample_idx], full_c.pixels[sample_idx],
            "full Recycle Bin should draw paper peaking above the lid"
        );
    }

    #[test]
    fn litefiles_icon_renders_non_transparent_pixels() {
        let mut c = Canvas::new(64, 64);
        c.draw_litefiles_icon(8.0, 8.0, 48.0);
        let center = c.pixels[32 * 64 + 32];
        assert!(
            ((center >> 24) & 0xFF) > 0,
            "litefiles icon center should be painted"
        );
        assert_eq!(
            c.pixels[0], 0,
            "corner outside icon should remain transparent"
        );
    }

    #[test]
    fn chevron_up_icon_renders_peak_pixel() {
        let mut c = Canvas::new(32, 32);
        c.draw_chevron_up_icon(16.0, 16.0, 16.0, (255, 255, 255, 255));
        let peak_y = (16.0f32 - 16.0 * 0.18).round() as usize;
        let peak = c.pixels[peak_y * 32 + 16];
        assert!(((peak >> 24) & 0xFF) > 120, "chevron peak should be opaque");
        assert_eq!(c.pixels[0], 0, "corner should stay transparent");
    }

    #[test]
    fn plus_icon_renders_center_pixel() {
        let mut c = Canvas::new(32, 32);
        c.draw_plus_icon(16.0, 16.0, 18.0, (255, 255, 255, 255));
        let center = c.pixels[16 * 32 + 16];
        assert!(
            ((center >> 24) & 0xFF) > 200,
            "plus center should be opaque"
        );
        assert_eq!(c.pixels[0], 0, "corner should stay transparent");
    }

    #[test]
    fn close_icon_renders_center_pixel() {
        let mut c = Canvas::new(32, 32);
        c.draw_close_icon(16.0, 16.0, 14.0, (255, 255, 255, 255));
        let center = c.pixels[16 * 32 + 16];
        assert!(
            ((center >> 24) & 0xFF) > 200,
            "close icon center should be opaque"
        );
        assert_eq!(c.pixels[0], 0, "corner should stay transparent");
    }

    #[test]
    fn notch_and_taskbar_rs_icons_render_non_transparent_pixels() {
        let mut c1 = Canvas::new(40, 40);
        c1.draw_notch_rs_icon(0.0, 0.0, 40.0);
        assert!(((c1.pixels[20 * 40 + 20] >> 24) & 0xFF) > 200);
        assert_eq!(c1.pixels[0], 0);

        let mut c2 = Canvas::new(40, 40);
        c2.draw_taskbar_rs_icon(0.0, 0.0, 40.0);
        assert!(((c2.pixels[20 * 40 + 20] >> 24) & 0xFF) > 150);
        assert_eq!(c2.pixels[0], 0);
    }

    #[test]
    fn blit_icon_bilinear_ignores_truncated_buffers() {
        let mut c = Canvas::new(32, 32);
        let bad = IconBitmap {
            width: 16,
            height: 16,
            pixels: vec![0xFFFF_FFFF; 4], // deliberately truncated
        };
        c.blit_icon_bilinear(&bad, 0.0, 0.0, 16.0, 16.0);
        assert_eq!(c.pixels[0], 0);
    }
}
