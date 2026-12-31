use super::kv;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Other,
}

pub(super) fn read(video: &str) -> Option<GpuVendor> {
    let vendor = kv::get_value(video, "VendorID")?;
    match vendor.trim().parse::<u16>().ok()? {
        0 | u16::MAX => None,
        0x10de => Some(GpuVendor::Nvidia),
        0x1002 => Some(GpuVendor::Amd),
        _ => Some(GpuVendor::Other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_cs2_adapter_without_guessing_when_vendor_id_is_missing() {
        for (id, expected) in [
            ("4318", Some(GpuVendor::Nvidia)),
            ("4098", Some(GpuVendor::Amd)),
            ("32902", Some(GpuVendor::Other)),
            ("0", None),
            ("65535", None),
            ("invalid", None),
        ] {
            let video = format!("\"video.cfg\"\n{{\n\"VendorID\" \"{id}\"\n}}");
            assert_eq!(read(&video), expected);
        }
        assert_eq!(read(""), None);
    }
}
