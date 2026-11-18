use weasel_native_protocol::{Composition, Menu, PanelColors};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, IntersectRect, PtInRect, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{Error, Result, w};
use windows_numerics::Vector2;

pub(super) struct Renderer {
    write: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
}

pub(super) struct Layout {
    preedit: Vec<Span>,
    preedit_height: i32,
    rows: Vec<Row>,
    selected: Option<usize>,
    text_left: i32,
    comment_left: i32,
    gap: i32,
    padding: i32,
    border: i32,
    radius: i32,
    pub(super) size: SIZE,
}

struct Text {
    shaped: IDWriteTextLayout,
    size: SIZE,
    overhang_left: f32,
}

struct Span {
    text: Text,
    left: i32,
    selected: bool,
}

struct Row {
    label: Text,
    candidate: Text,
    comment: Option<Text>,
    bounds: RECT,
}

impl Renderer {
    pub(super) fn new() -> Result<Self> {
        unsafe {
            let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            })?;
            let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            Ok(Self {
                write,
                target,
                brush,
            })
        }
    }

    pub(super) fn measure(
        &self,
        dpi: i32,
        composition: Option<&Composition>,
        menu: Option<&Menu>,
        available: SIZE,
    ) -> Result<Layout> {
        // Dimensions from Weasel Lab's vertical layout. The old grey border is 3 px wide.
        let scale = |dip| dip * dpi / 96;
        let border = scale(3);
        let margin = scale(12);
        let inset = margin + border / 2;
        let gap = scale(4);
        let padding = scale(2);
        let format = unsafe {
            let format = self.write.CreateTextFormat(
                w!("Microsoft YaHei"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                14.0 * dpi as f32 / 72.0,
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format
        };
        let measure = |text: &str| Text::measure(&self.write, &format, text);
        let mut preedit = Vec::new();
        let mut preedit_width = 0;
        let mut preedit_height = 0;
        if let Some(composition) = composition {
            let text = &composition.preedit;
            let selection = composition.selection.clone();
            let [before, selected, after] = if selection.is_empty() {
                [text.as_str(), "", ""]
            } else {
                [
                    &text[..selection.start],
                    &text[selection.clone()],
                    &text[selection.end..],
                ]
            };
            for (part, selected) in [(before, false), (selected, true), (after, false)] {
                if part.is_empty() {
                    continue;
                }
                let text = measure(part)?;
                if !preedit.is_empty() {
                    preedit_width += gap;
                }
                let left = inset + preedit_width;
                preedit_width += text.size.cx;
                preedit_height = preedit_height.max(text.size.cy);
                preedit.push(Span {
                    text,
                    left,
                    selected,
                });
            }
        }

        let mut y = inset + preedit_height;
        let mut rows = Vec::new();
        let mut candidate_width = 0;
        let mut comment_start = 0;
        let mut comment_width = 0;
        if let Some(menu) = menu {
            if !preedit.is_empty() {
                y += scale(10);
            }
            for item in &menu.candidates {
                if !rows.is_empty() {
                    y += scale(5);
                }
                let label = measure(&item.label)?;
                let candidate = measure(&item.text)?;
                let width = label.size.cx + gap + candidate.size.cx;
                candidate_width = candidate_width.max(width);
                let comment = if item.comment.is_empty() {
                    None
                } else {
                    let comment = measure(&item.comment)?;
                    comment_start = comment_start.max(width + gap);
                    comment_width = comment_width.max(comment.size.cx);
                    Some(comment)
                };
                let height = label
                    .size
                    .cy
                    .max(candidate.size.cy)
                    .max(comment.as_ref().map_or(0, |text| text.size.cy));
                let bounds = RECT {
                    left: inset - padding,
                    top: y - padding,
                    right: 0,
                    bottom: y + height + padding,
                };
                rows.push(Row {
                    label,
                    candidate,
                    comment,
                    bounds,
                });
                y += height;
            }
        }
        let candidates_width = candidate_width.max(comment_start + comment_width);
        let min_width = if rows.is_empty() { 0 } else { scale(160) };
        let horizontal_margin = margin * 2 + border;
        let size = SIZE {
            cx: (preedit_width.max(candidates_width) + horizontal_margin)
                .max(min_width + border)
                .min(available.cx),
            cy: (y + horizontal_margin - inset).min(available.cy),
        };
        for row in &mut rows {
            row.bounds.right = size.cx - (horizontal_margin - inset) + padding;
        }
        let content_width = size.cx - horizontal_margin;
        Ok(Layout {
            preedit,
            preedit_height,
            rows,
            selected: menu.map(|menu| menu.highlight),
            text_left: inset,
            comment_left: inset + comment_start + (content_width - candidates_width).max(0),
            gap,
            padding,
            border,
            radius: scale(4),
            size,
        })
    }

    pub(super) fn draw(&self, layout: &Layout, colors: &PanelColors) -> Result<Surface> {
        let surface = Surface::new(layout.size)?;
        let panel = RECT {
            right: layout.size.cx,
            bottom: layout.size.cy,
            ..RECT::default()
        };
        let outer_radius = layout.radius as f32 + layout.border as f32 / 2.0;
        let top = layout.text_left;
        let padding = layout.padding;
        unsafe {
            self.target.BindDC(surface.dc, &panel)?;
            self.target.BeginDraw();
            self.target.Clear(None);
            self.fill(panel, outer_radius, colors.border);
            if colors.border != colors.background {
                let border = layout.border;
                let inside = RECT {
                    left: border,
                    top: border,
                    right: panel.right - border,
                    bottom: panel.bottom - border,
                };
                self.fill(inside, outer_radius - border as f32, colors.background);
            }
            for span in &layout.preedit {
                let color = if span.selected {
                    let rect = RECT {
                        left: span.left - padding,
                        top: top - padding,
                        right: (span.left + span.text.size.cx + padding)
                            .min(panel.right - top + padding),
                        bottom: top + layout.preedit_height + padding,
                    };
                    self.fill(rect, layout.radius as f32, colors.preedit_highlight);
                    colors.selected_preedit
                } else {
                    colors.preedit
                };
                self.text(&span.text, span.left, top, layout.preedit_height, color);
            }
            for (index, row) in layout.rows.iter().enumerate() {
                let (label_color, candidate_color, comment_color) =
                    if layout.selected == Some(index) {
                        self.fill(row.bounds, layout.radius as f32, colors.candidate_highlight);
                        (
                            colors.selected_label,
                            colors.selected_candidate,
                            colors.selected_comment,
                        )
                    } else {
                        (colors.label, colors.candidate, colors.comment)
                    };
                let y = row.bounds.top + padding;
                let height = row.bounds.bottom - row.bounds.top - padding * 2;
                let left = layout.text_left;
                self.text(&row.label, left, y, height, label_color);
                self.text(
                    &row.candidate,
                    left + row.label.size.cx + layout.gap,
                    y,
                    height,
                    candidate_color,
                );
                if let Some(comment) = &row.comment {
                    self.text(comment, layout.comment_left, y, height, comment_color);
                }
            }
            self.target.EndDraw(None, None)?;
        }
        Ok(surface)
    }

    fn fill(&self, rect: RECT, radius: f32, color: u32) {
        let rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.left as f32,
                top: rect.top as f32,
                right: rect.right as f32,
                bottom: rect.bottom as f32,
            },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.brush.SetColor(&solid_bgr(color));
            self.target.FillRoundedRectangle(&rect, &self.brush);
        }
    }

    fn text(&self, text: &Text, left: i32, top: i32, height: i32, color: u32) {
        let origin = Vector2 {
            X: left as f32 + text.overhang_left,
            Y: (top + (height - text.size.cy) / 2) as f32,
        };
        unsafe {
            self.brush.SetColor(&solid_bgr(color));
            self.target.DrawTextLayout(
                origin,
                &text.shaped,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }
}

impl Layout {
    pub(super) fn hit_test(&self, point: POINT) -> Option<usize> {
        let panel = RECT {
            right: self.size.cx,
            bottom: self.size.cy,
            ..RECT::default()
        };
        self.rows.iter().position(|row| {
            let mut visible = RECT::default();
            unsafe {
                IntersectRect(&mut visible, &panel, &row.bounds).as_bool()
                    && PtInRect(&visible, point).as_bool()
            }
        })
    }
}

impl Text {
    fn measure(factory: &IDWriteFactory, format: &IDWriteTextFormat, text: &str) -> Result<Self> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let shaped = factory.CreateTextLayout(&wide, format, 0.0, 0.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            shaped.GetMetrics(&mut metrics)?;
            shaped.SetMaxWidth(metrics.widthIncludingTrailingWhitespace)?;
            shaped.SetMaxHeight(metrics.height)?;
            let overhang = shaped.GetOverhangMetrics()?;
            let extra = |pixel| if pixel > 0.0 { (pixel + 1.0) as i32 } else { 0 };
            let size = SIZE {
                cx: metrics.widthIncludingTrailingWhitespace.ceil() as i32
                    + extra(overhang.left)
                    + extra(overhang.right),
                cy: metrics.height.ceil() as i32 + extra(overhang.top) + extra(overhang.bottom),
            };
            Ok(Self {
                shaped,
                size,
                overhang_left: overhang.left.max(0.0),
            })
        }
    }
}

fn solid_bgr(color: u32) -> D2D1_COLOR_F {
    let part = |shift: u32| ((color >> shift) & 0xffu32) as f32 / 255.0;
    D2D1_COLOR_F {
        r: part(0),
        g: part(8),
        b: part(16),
        a: 1.0,
    }
}

pub(super) struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    size: SIZE,
    #[cfg(test)]
    pixels: *mut u8,
}

impl Surface {
    fn new(size: SIZE) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let surface = Self {
                dc,
                bitmap,
                size,
                #[cfg(test)]
                pixels: bits.cast(),
            };
            if dc.is_invalid() {
                return Err(Error::from_thread());
            }
            SelectObject(dc, HGDIOBJ(bitmap.0));
            Ok(surface)
        }
    }

    pub(super) fn display(&self, hwnd: HWND, origin: POINT) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&origin),
                Some(&self.size),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }

    #[cfg(test)]
    pub(super) fn pixels(&self) -> &[u8] {
        unsafe {
            windows::Win32::Graphics::Gdi::GdiFlush().ok().unwrap();
            std::slice::from_raw_parts(self.pixels, (self.size.cx * self.size.cy * 4) as usize)
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
        }
    }
}
