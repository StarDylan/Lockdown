//! A monitor, as the windows are laid out on it.

/// One monitor, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Monitor {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f64,
    pub primary: bool,
}

impl Monitor {
    /// Logical pixels to physical on this monitor.
    pub fn px(&self, logical: f64) -> i32 {
        (logical * self.scale).round() as i32
    }

    /// `[x, y, width, height]` in physical pixels on this monitor.
    pub fn place(&self, rect: [i32; 4]) -> crate::ui::Place {
        crate::ui::Place {
            rect,
            scale: self.scale,
        }
    }
}
