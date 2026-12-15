//! Bounded, little-endian reads shared by the original data formats.
use crate::{error, Result};
use glam::{Mat4, Quat, Vec2, Vec3};

/// This localized edition mixes ASCII, GBK and the occasional Shift-JIS string.
pub fn text(bytes: &[u8]) -> String {
    let bytes = bytes.split(|&b| b == 0).next().unwrap_or_default();
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.into();
    }
    let (s, _, bad) = encoding_rs::GBK.decode(bytes);
    if bad {
        let (sjis, _, bad) = encoding_rs::SHIFT_JIS.decode(bytes);
        if !bad {
            return sjis.into_owned();
        }
    }
    s.into_owned()
}

pub fn inverted(bytes: &[u8]) -> String {
    text(&bytes.iter().take_while(|&&b| b != 255).map(|b| !b).collect::<Vec<_>>())
}

pub struct Reader<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    pub fn left(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.left() {
            return Err(error(format!("文件不完整，偏移 {:#x} 需要 {n} 字节，剩余 {}",self.pos,self.left())));
        }
        let start = self.pos;
        self.pos += n;
        Ok(&self.data[start..self.pos])
    }
    pub fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn count(&mut self, max: usize, label: &str) -> Result<usize> {
        let n = self.u32()? as usize;
        if n > max {
            return Err(error(format!("{label} 超过限制 ({n} > {max})，偏移 {:#x}",self.pos-4)));
        }
        Ok(n)
    }
    pub fn name(&mut self) -> Result<String> {
        let n = self.count(4096,"字符串长度")?;
        Ok(inverted(self.take(n)?))
    }
    pub fn f32(&mut self) -> Result<f32> {
        let v = f32::from_bits(self.u32()?);
        if v.is_finite() {
            Ok(v)
        } else {
            Err(error(format!("浮点数无效，偏移 {:#x}",self.pos-4)))
        }
    }
    pub fn vec2(&mut self) -> Result<Vec2> {
        Ok(Vec2::new(self.f32()?,self.f32()?))
    }
    pub fn vec3(&mut self) -> Result<Vec3> {
        Ok(Vec3::new(self.f32()?,self.f32()?,self.f32()?))
    }
    pub fn quat(&mut self) -> Result<Quat> {
        Ok(Quat::from_xyzw(self.f32()?,self.f32()?,self.f32()?,self.f32()?))
    }
    pub fn matrix(&mut self) -> Result<Mat4> {
        // DirectX row vectors in row-major order are already the memory layout
        // of the equivalent transposed, column-vector matrix in glam.
        let mut values=[0.0;16];
        for x in &mut values { *x=self.f32()?; }
        Ok(Mat4::from_cols_array(&values))
    }
}
