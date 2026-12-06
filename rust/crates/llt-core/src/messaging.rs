use tokio::sync::broadcast;

use crate::settings::types::{
    NotificationDuration, NotificationPosition, NotificationType, OsdItem, RGBColor, SensorItem,
    ToggleState,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationOverrides {
    pub icon_override: Option<i32>,
    pub color_override: Option<RGBColor>,
    pub text_color_override: Option<RGBColor>,
    pub position_override: Option<NotificationPosition>,
    pub duration_override: Option<NotificationDuration>,
}

/// Complete typed parity of all 13 `IMessage` types in `LenovoLegionToolkit.Lib/Messaging/Messages/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppMessage {
    DashboardElementChanged {
        items: Vec<SensorItem>,
    },
    DriverKeyPressed {
        key_code: u32,
    },
    FanStateChanged {
        state: i32,
    },
    FeatureStateChanged {
        feature: String,
        state: String,
    },
    ItsModeToggleRequested,
    Notification {
        kind: NotificationType,
        overrides: Option<NotificationOverrides>,
        args: Vec<String>,
    },
    OsdAppearanceChanged,
    OsdChanged {
        state: ToggleState,
        set_preference: bool,
    },
    OsdElementChanged {
        items: Vec<OsdItem>,
    },
    RgbKeyboardBacklightChanged,
    SensorDashboardSwapped,
    ShowApp,
    SpectrumBacklightChanged,
}

#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<AppMessage>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(256)
    }
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _rx) = broadcast::channel(capacity.max(16));
        Self { tx }
    }

    pub fn publish(&self, message: AppMessage) -> usize {
        self.tx.send(message).unwrap_or(0)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppMessage> {
        self.tx.subscribe()
    }
}
