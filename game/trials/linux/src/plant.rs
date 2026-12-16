//! Plant Life uses a baked art catalogue alongside its shaders.
#![forbid(unsafe_code)]
use super::*;

impl Canvas {
    pub(super) fn garden(bundle: &[u8], digest: &str, assets: &[u8]) -> Result<Self, String> {
        use exact_game_plant_life::{contract_hud, Args};
        let pin = option_env!("EXACT_LINUX_ASSET_SHA").ok_or("build with the artwork digest")?;
        let hash: String = exact_gpu_manifest::sha256(assets)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if hash != pin {
            return Err("artwork does not match the game".into());
        }
        let gpu = VulkanDevice::for_readback(
            Capabilities::BASE_INSTANCE | Capabilities::INDIRECT_FIRST_INSTANCE,
        )?;
        let world = contract_hud::hosted_with_assets_for(
            Args::default(),
            Some(bundle),
            Some(assets),
            gpu.capabilities(),
            false,
        )
        .map_err(reason)?
        .with_bundle_sha256_hex(digest)
        .map_err(reason)?;
        Self::mount(world, gpu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the baked art, shaders and an indirect Vulkan device"]
    fn garden_plays_on_the_baked_device() {
        let bundle = std::fs::read(std::env::var("EXACT_LINUX_WORLD").unwrap()).unwrap();
        let digest = std::env::var("EXACT_LINUX_SHA").unwrap();
        let mut assets = std::fs::read(std::env::var("EXACT_LINUX_ASSETS").unwrap()).unwrap();
        assets[0] ^= 1;
        assert!(Canvas::garden(&bundle, &digest, &assets).is_err());
        assets[0] ^= 1;
        let mut canvas = Canvas::garden(&bundle, &digest, &assets).unwrap();
        let audio = canvas.world.audio_output().unwrap();
        audio.configure(48_000).unwrap();
        let mut sound = vec![0f32; 3200];
        let mut pcm = [0i16; 3200];
        let mut peak = 0f32;
        let mut integer_peak = 0;
        let mut cues = Vec::new();
        let period = 33_333_334;
        for i in 0..9 {
            let now = i * period;
            match i {
                1 => canvas.key(now, "KeyE", true).unwrap(),
                2 => {
                    canvas.key(now, "KeyE", false).unwrap();
                    canvas.key(now, "KeyQ", true).unwrap();
                }
                3 => canvas.key(now, "KeyQ", false).unwrap(),
                4 => canvas.post(now, "buy 0").unwrap(),
                _ => {}
            }
            let started = Instant::now();
            let result = canvas.draw([390, 700], now, period);
            eprintln!("garden frame {i} took {:?}", started.elapsed());
            result.unwrap();
            let hud: serde_json::Value = serde_json::from_str(&canvas.record).unwrap();
            assert_eq!(hud["coins"], if i >= 4 { 10 } else { 20 });
            assert_eq!(hud["water"], if i >= 2 { 2 } else { 3 });
            assert_eq!(hud["plants"], if i >= 1 { 1 } else { 0 });
            if i % 2 == 0 {
                sound::fill(audio.as_ref(), 48_000, &mut sound);
                for sample in &sound {
                    assert!(sample.is_finite());
                    peak = peak.max(sample.abs());
                }
            } else {
                sound::fill(audio.as_ref(), 48_000, &mut pcm);
                integer_peak =
                    integer_peak.max(pcm.iter().map(|v| v.unsigned_abs()).max().unwrap());
            }
            cues.extend(canvas.world.take_haptics());
        }
        assert!(peak > 0.001);
        assert!(integer_peak > 32);
        assert!(cues
            .iter()
            .any(|h| h.kind == exact_game_host::HAPTIC_IMPACT_LIGHT));
        let green = canvas
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|[r, g, b, _]| g > r && g > b && *g > 50)
            .count();
        assert!(green > 1000, "only {green} green pixels");
    }
}
