//! The title's Series X output at 2560x1440 instead of 3840x2160, from
//! DexNom/VIctory (ab34a8b2, "native_1440p.rs"). The stock image renders
//! the scene at two thirds of 4K and scales it up to a 4K output; here the
//! output is 1440p and the scene is drawn at that size (`VICTORY_NATIVE_1440P=1`)
//! or smaller and scaled up by the title's own temporal pass
//! (`VICTORY_RENDER_1080P=1`: 1920x1080; `VICTORY_RENDER_HEIGHT=900` or `720`:
//! 1600x900 or 1280x720, less of the card's time and memory for a softer
//! picture). Only the one retail build is patched.
use anyhow::{Context, Result, ensure};
use victory_formats::texture::{Dimension, Swizzle, Texture, TextureDesc};
use victory_loader::PreparedImage;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const WIDTH: u32 = 2560;
const HEIGHT: u32 = 1440;
const SDR_MODE: u32 = 0x0615_c100;
const STOCK_SDR_MODE: [u8; 16] = [0, 15, 0, 0, 112, 8, 0, 0, 60, 0, 0, 0, 1, 0, 0, 0];

/// `render_height`: the scene's height (16:9) where it is drawn smaller than
/// the output and scaled up; `None`: at the output's size.
pub(super) fn prepare(image: &mut PreparedImage, render_height: Option<u32>) -> Result<()> {
    ensure!(
        image.original_hash.to_hex().as_str() == RETAIL_BUILD,
        "Native 1440p is unavailable for this retail game build"
    );

    let mode = field::<16>(image, SDR_MODE)?;
    ensure!(
        *mode == STOCK_SDR_MODE,
        "Unexpected Series X SDR mode"
    );
    mode[..4].copy_from_slice(&WIDTH.to_le_bytes());
    mode[4..8].copy_from_slice(&HEIGHT.to_le_bytes());

    // Two 64 KiB-aligned, tiled RGBA8 scanout buffers. The reservation is
    // rounded to 2 MiB, matching the title's allocation check.
    let texture = Texture::new(&TextureDesc {
        dimension: Dimension::Tex2d,
        width: WIDTH,
        height: HEIGHT,
        depth_or_array: 1,
        mips: 1,
        format: 28,
        samples: 1,
        swizzle: Swizzle::SW_64KB_D_X,
    })
    .map_err(|error| anyhow::anyhow!("Native 1440p SDR layout: {error:?}"))?;
    let pool_size =
        u32::try_from((texture.size.next_multiple_of(64 * 1024) * 2).next_multiple_of(2 << 20))?;
    let reservation = field::<5>(image, 0x0247_ad4a)?;
    ensure!(
        *reservation == [0xb9, 0, 0, 0, 4],
        "Unexpected Series X scanout reservation"
    );
    reservation[1..].copy_from_slice(&pool_size.to_le_bytes());

    let scale = field::<4>(image, 0x028f_1e7e)?;
    ensure!(
        *scale == (2.0f32 / 3.0).to_le_bytes(),
        "Unexpected Series X temporal scene scale"
    );
    let (render_width, render_height) = match render_height {
        Some(h) => (h * 16 / 9, h),
        None => (WIDTH, HEIGHT),
    };
    *scale = (render_width as f32 / WIDTH as f32).to_le_bytes();

    // Settings uses a separate viewport setter to lay out its preview
    // panels. It loads the legacy UI dimensions, which stay at 3840×2160
    // even when the game has allocated a native 1440p UI surface. Read the
    // selected SDR mode for that viewport, before calculating its centre.
    const UI_VIEWPORT_LOAD: u32 = 0x0580_48d4;
    let viewport = field::<8>(image, UI_VIEWPORT_LOAD)?;
    ensure!(
        *viewport == [0xc5, 0xfb, 0x10, 0x0d, 0x10, 0xf0, 0x13, 0x05],
        "Unexpected Settings viewport size load"
    );
    let displacement = (SDR_MODE as i32) - (UI_VIEWPORT_LOAD as i32 + 8);
    viewport[4..].copy_from_slice(&displacement.to_le_bytes());
    println!(
        "output         {WIDTH}x{HEIGHT}, the scene drawn at {render_width}x{render_height} \
         (scanout pool {pool_size} bytes)"
    );
    Ok(())
}

fn field<const N: usize>(image: &mut PreparedImage, rva: u32) -> Result<&mut [u8; N]> {
    let offset = image
        .info
        .rva_to_file_offset(rva)
        .context("Display profile field missing")? as usize;
    image
        .bytes
        .get_mut(offset..offset + N)
        .context("Incomplete display profile field")?
        .try_into()
        .context("Invalid display profile field length")
}
