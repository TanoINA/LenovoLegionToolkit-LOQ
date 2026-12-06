use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

pub const PIPE_NAME: &str = "LenovoLegionToolkit-IPC-0";
pub const MAX_MESSAGE_SIZE: usize = 1024 * 1024;

pub const REGISTERED_FEATURES: &[&str] = &[
    "always-on-usb",
    "battery",
    "battery-night-charge",
    "flip-to-start",
    "fn-lock",
    "hdr",
    "hybrid-mode",
    "instant-boot",
    "microphone",
    "one-level-white-keyboard-backlight",
    "over-drive",
    "panel-logo-backlight",
    "ports-backlight",
    "power-mode",
    "refresh-rate",
    "resolution",
    "speaker",
    "touchpad-lock",
    "win-key",
    "white-keyboard-backlight",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum IpcOperation {
    Unknown = 0,
    ListFeatures = 1,
    ListFeatureValues = 2,
    ListQuickActions = 3,
    GetFeatureValue = 4,
    SetFeatureValue = 5,
    GetSpectrumProfile = 6,
    SetSpectrumProfile = 7,
    GetSpectrumBrightness = 8,
    SetSpectrumBrightness = 9,
    GetRGBPreset = 10,
    SetRGBPreset = 11,
    QuickAction = 12,
}

impl IpcOperation {
    pub fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Unknown),
            1 => Some(Self::ListFeatures),
            2 => Some(Self::ListFeatureValues),
            3 => Some(Self::ListQuickActions),
            4 => Some(Self::GetFeatureValue),
            5 => Some(Self::SetFeatureValue),
            6 => Some(Self::GetSpectrumProfile),
            7 => Some(Self::SetSpectrumProfile),
            8 => Some(Self::GetSpectrumBrightness),
            9 => Some(Self::SetSpectrumBrightness),
            10 => Some(Self::GetRGBPreset),
            11 => Some(Self::SetRGBPreset),
            12 => Some(Self::QuickAction),
            _ => None,
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "unknown" => Some(Self::Unknown),
            "listfeatures" => Some(Self::ListFeatures),
            "listfeaturevalues" => Some(Self::ListFeatureValues),
            "listquickactions" => Some(Self::ListQuickActions),
            "getfeaturevalue" => Some(Self::GetFeatureValue),
            "setfeaturevalue" => Some(Self::SetFeatureValue),
            "getspectrumprofile" => Some(Self::GetSpectrumProfile),
            "setspectrumprofile" => Some(Self::SetSpectrumProfile),
            "getspectrumbrightness" => Some(Self::GetSpectrumBrightness),
            "setspectrumbrightness" => Some(Self::SetSpectrumBrightness),
            "getrgbpreset" => Some(Self::GetRGBPreset),
            "setrgbpreset" => Some(Self::SetRGBPreset),
            "quickaction" => Some(Self::QuickAction),
            _ => None,
        }
    }
}

impl Serialize for IpcOperation {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i32(*self as i32)
    }
}

impl<'de> Deserialize<'de> for IpcOperation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OpVisitor;

        impl<'de> de::Visitor<'de> for OpVisitor {
            type Value = IpcOperation;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an integer (0..12) or IpcOperation name")
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                IpcOperation::from_i64(v)
                    .ok_or_else(|| E::custom(format!("invalid IpcOperation value: {v}")))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                let signed = i64::try_from(v)
                    .map_err(|_| E::custom(format!("invalid IpcOperation value: {v}")))?;
                self.visit_i64(signed)
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                if let Ok(n) = v.parse::<i64>() {
                    return self.visit_i64(n);
                }
                IpcOperation::from_name(v)
                    .ok_or_else(|| E::custom(format!("invalid IpcOperation name: {v}")))
            }
        }

        deserializer.deserialize_any(OpVisitor)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcRequest {
    #[serde(rename = "Operation", default)]
    pub operation: Option<IpcOperation>,
    #[serde(rename = "Name", default)]
    pub name: Option<String>,
    #[serde(rename = "Value", default)]
    pub value: Option<String>,
}

impl IpcRequest {
    pub fn new(operation: IpcOperation) -> Self {
        Self {
            operation: Some(operation),
            name: None,
            value: None,
        }
    }

    pub fn with_name(operation: IpcOperation, name: impl Into<String>) -> Self {
        Self {
            operation: Some(operation),
            name: Some(name.into()),
            value: None,
        }
    }

    pub fn with_value(operation: IpcOperation, value: impl Into<String>) -> Self {
        Self {
            operation: Some(operation),
            name: None,
            value: Some(value.into()),
        }
    }

    pub fn with_name_value(
        operation: IpcOperation,
        name: impl Into<String>,
        value: Option<String>,
    ) -> Self {
        Self {
            operation: Some(operation),
            name: Some(name.into()),
            value,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcResponse {
    #[serde(rename = "Success")]
    pub success: bool,
    #[serde(rename = "Message", default)]
    pub message: Option<String>,
}

impl IpcResponse {
    pub fn ok(message: Option<String>) -> Self {
        Self {
            success: true,
            message,
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            success: false,
            message: Some(message.into()),
        }
    }
}
