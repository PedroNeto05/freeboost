//! Estado real do HAGS (Agendamento de GPU acelerado por hardware), lido do driver de vídeo.
//!
//! Só leitura: `D3DKMTEnumAdapters2` + `D3DKMTQueryAdapterInfo(KMTQAITYPE_WDDM_2_7_CAPS)`, os mesmos
//! dados que o dxdiag mostra em "Hardware Scheduling". Sem o valor `HwSchMode` no registro, o que vale
//! é o padrão do driver — em placas novas ele já vem ligado.

/// Capacidades de HAGS somadas de todas as placas de vídeo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HagsCaps {
    /// Alguma placa/driver suporta HAGS.
    pub supported: bool,
    /// HAGS rodando agora em alguma placa que suporta.
    pub enabled: bool,
    /// O driver liga o HAGS por padrão (sem `HwSchMode`).
    pub enabled_by_default: bool,
}

impl HagsCaps {
    /// Bits de `D3DKMT_WDDM_2_7_CAPS`: HwSchSupported, HwSchEnabled, HwSchEnabledByDefault.
    pub fn from_bits(bits: u32) -> Self {
        let supported = bits & 1 != 0;
        Self {
            supported,
            enabled: supported && bits & 2 != 0,
            enabled_by_default: supported && bits & 4 != 0,
        }
    }

    fn merge(self, other: Self) -> Self {
        Self {
            supported: self.supported || other.supported,
            enabled: self.enabled || other.enabled,
            enabled_by_default: self.enabled_by_default || other.enabled_by_default,
        }
    }
}

/// `None` = não deu para consultar (driver antigo, sem WDDM 2.7): nada é afirmado.
/// Consultado uma vez por execução: suporte e estado do HAGS só mudam com reinício ou troca de driver.
pub fn hags_caps() -> Option<HagsCaps> {
    static CACHE: std::sync::OnceLock<Option<HagsCaps>> = std::sync::OnceLock::new();
    *CACHE.get_or_init(query_hags_caps)
}

fn query_hags_caps() -> Option<HagsCaps> {
    use windows::Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTERINFO, D3DKMT_CLOSEADAPTER, D3DKMT_ENUMADAPTERS2, D3DKMT_QUERYADAPTERINFO, D3DKMT_WDDM_2_7_CAPS,
        D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTQueryAdapterInfo, KMTQAITYPE_WDDM_2_7_CAPS,
    };

    // SAFETY: buffers do tamanho informado à API; os handles abertos pelo EnumAdapters2 são fechados.
    unsafe {
        let mut e = D3DKMT_ENUMADAPTERS2::default();
        if D3DKMTEnumAdapters2(&mut e).is_err() || e.NumAdapters == 0 {
            return None;
        }
        let mut adapters = vec![D3DKMT_ADAPTERINFO::default(); e.NumAdapters as usize];
        e.pAdapters = adapters.as_mut_ptr();
        if D3DKMTEnumAdapters2(&mut e).is_err() {
            return None;
        }
        adapters.truncate(e.NumAdapters as usize);

        let mut out: Option<HagsCaps> = None;
        for a in &adapters {
            let mut caps = D3DKMT_WDDM_2_7_CAPS::default();
            let mut q = D3DKMT_QUERYADAPTERINFO {
                hAdapter: a.hAdapter,
                Type: KMTQAITYPE_WDDM_2_7_CAPS,
                pPrivateDriverData: (&mut caps as *mut D3DKMT_WDDM_2_7_CAPS).cast(),
                PrivateDriverDataSize: std::mem::size_of::<D3DKMT_WDDM_2_7_CAPS>() as u32,
            };
            if D3DKMTQueryAdapterInfo(&mut q).is_ok() {
                let c = HagsCaps::from_bits(caps.Anonymous.Value);
                out = Some(out.map_or(c, |o| o.merge(c)));
            }
            let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter });
        }
        out
    }
}

/// Motivo (traduzido) para não deixar LIGAR o HAGS (`None` = liberado ou não deu para saber).
pub fn hags_lock(caps: Option<HagsCaps>) -> Option<String> {
    caps.filter(|c| !c.supported)
        .map(|_| rust_i18n::t!("tweaks.unavailable.hags").into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_bits() {
        assert_eq!(HagsCaps::from_bits(0), HagsCaps::default());
        let on = HagsCaps::from_bits(0b111);
        assert!(on.supported && on.enabled && on.enabled_by_default);
        // Sem suporte, os outros bits não contam.
        assert_eq!(HagsCaps::from_bits(0b110), HagsCaps::default());
        let off = HagsCaps::from_bits(0b001);
        assert!(off.supported && !off.enabled);
        // iGPU sem suporte + GPU dedicada com HAGS ligado.
        let merged = HagsCaps::from_bits(0).merge(HagsCaps::from_bits(0b011));
        assert!(merged.supported && merged.enabled);
    }

    #[test]
    fn lock_only_when_known_unsupported() {
        assert_eq!(hags_lock(None), None);
        assert_eq!(hags_lock(Some(HagsCaps::from_bits(1))), None);
        assert_eq!(
            hags_lock(Some(HagsCaps::from_bits(0))).as_deref(),
            Some(&*rust_i18n::t!("tweaks.unavailable.hags"))
        );
        assert!(rust_i18n::t!("tweaks.unavailable.hags", locale = "pt-BR").contains("não suporta o HAGS"));
    }

    /// Somente leitura: `cargo test --lib gpu::tests::live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live() {
        println!("{:?}", hags_caps());
    }
}
