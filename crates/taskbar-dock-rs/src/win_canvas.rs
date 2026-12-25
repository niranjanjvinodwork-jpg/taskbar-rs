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
