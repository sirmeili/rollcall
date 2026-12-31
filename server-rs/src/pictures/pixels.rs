//! A picture's pixels, without the file they were in.

use super::held::Held;

pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub kind: Kind,
    /// Row by row. Each pixel has as many bytes as its kind says.
    pub data: Vec<u8>,
}

/// What the bytes of a pixel are.
pub enum Kind {
    Grey,
    /// With how opaque it is.
    GreyAlpha,
    Rgb,
    Rgba,
    /// The number of one of these colors.
    Palette(Palette),
}

pub struct Palette {
    /// Three bytes for each.
    pub colors: Vec<u8>,
    /// How opaque each is. Those it leaves out are wholly so.
    pub alphas: Vec<u8>,
}

impl Kind {
    fn bytes(&self) -> usize {
        match self {
            Self::Grey | Self::Palette(_) => 1,
            Self::GreyAlpha => 2,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }
}

impl Pixels {
    /// Upright, for a picture from a camera that was held this way.
    pub fn turned(self, held: Held) -> Self {
        if held == Held::Upright {
            return self;
        }
        let (width, height) = (self.width as usize, self.height as usize);
        let (new_width, new_height) = if held.is_on_its_side() {
            (height, width)
        } else {
            (width, height)
        };
        let bytes = self.kind.bytes();
        let mut data = Vec::with_capacity(self.data.len());
        for y in 0..new_height {
            for x in 0..new_width {
                // Where this pixel was.
                let (from_x, from_y) = match held {
                    Held::Upright => (x, y),
                    Held::Mirrored => (width - 1 - x, y),
                    Held::UpsideDown => (width - 1 - x, height - 1 - y),
                    Held::MirroredUpsideDown => (x, height - 1 - y),
                    Held::MirroredLeft => (y, x),
                    Held::Left => (y, height - 1 - x),
                    Held::MirroredRight => (width - 1 - y, height - 1 - x),
                    Held::Right => (width - 1 - y, x),
                };
                let start = (from_y * width + from_x) * bytes;
                data.extend_from_slice(&self.data[start..start + bytes]);
            }
        }
        Self {
            width: new_width as u32,
            height: new_height as u32,
            kind: self.kind,
            data,
        }
    }

    /// In red, green and blue. What can be seen through is laid over white.
    pub fn over_white(self) -> Self {
        let data = match &self.kind {
            Kind::Rgb => return self,
            Kind::Grey => self.each(|pixel| [pixel[0]; 3]),
            Kind::GreyAlpha => self.each(|pixel| [over_white(pixel[0], pixel[1]); 3]),
            Kind::Rgba => {
                self.each(|pixel| [0, 1, 2].map(|color| over_white(pixel[color], pixel[3])))
            }
            Kind::Palette(palette) => {
                // Worked out once for each color. A number without a color is black.
                let mut colors = [[0; 3]; 256];
                let known = palette.colors.as_chunks::<3>().0;
                for (number, (shown, color)) in colors.iter_mut().zip(known).enumerate() {
                    let alpha = palette.alphas.get(number).copied().unwrap_or(255);
                    *shown = color.map(|color| over_white(color, alpha));
                }
                self.each(|pixel| colors[usize::from(pixel[0])])
            }
        };
        Self {
            kind: Kind::Rgb,
            data,
            ..self
        }
    }

    fn each(&self, color: impl Fn(&[u8]) -> [u8; 3]) -> Vec<u8> {
        let mut colors = Vec::with_capacity(self.data.len() / self.kind.bytes() * 3);
        for pixel in self.data.chunks_exact(self.kind.bytes()) {
            colors.extend(color(pixel));
        }
        colors
    }
}

fn over_white(color: u8, alpha: u8) -> u8 {
    let (color, alpha) = (u32::from(color), u32::from(alpha));
    // Half of 255 is added to round it.
    let mixed = (color * alpha + 255 * (255 - alpha) + 127) / 255;
    mixed.try_into().unwrap_or(u8::MAX)
}
