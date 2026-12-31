//! What Remote's page does: each act is `weft remote`'s to carry out.

use super::*;

impl WeftDesktopApp {
    /// What a button of Remote's page does.
    pub(super) fn remote_sheet_act(&mut self, a: SheetAct) {
        match a {
            SheetAct::RemoteOn => {
                self.forget_machine_failed(|j| j.kind == "remote");
                self.remote_act(serde_json::json!({"act": "on"}))
            }
            SheetAct::RemoteOff => {
                self.remote_act(serde_json::json!({"act": "off"}));
                self.dialogs.bar = BottomBarState::None;
            }
            SheetAct::RemotePick(tunnel) => self.settings.remote_pick = Some(tunnel),
            SheetAct::RemoteUse => {
                if let Some(tunnel) = self.tunnel_picked() {
                    self.settings.remote_pick = None;
                    self.forget_machine_failed(|j| j.kind == "remote");
                    self.remote_act(serde_json::json!({"act": "choose", "tunnel": tunnel}));
                }
            }
            SheetAct::RemoteLook => self.remote_act(serde_json::json!({"act": "look"})),
            SheetAct::RemoteSignIn => self.remote_act(serde_json::json!({"act": "sign_in"})),
            SheetAct::RemoteCancel => self.remote_act(serde_json::json!({"act": "cancel"})),
            SheetAct::RemoteChangeTunnel => {
                self.settings.remote_pick = None;
                self.remote_act(serde_json::json!({"act": "change_tunnel"}))
            }
            SheetAct::AskRemoveDevice { device, name } => {
                let about = [("device", name.as_str())];
                self.asks_first("remove_device", &about, SheetAct::RemoveDevice(device));
            }
            SheetAct::RemoveDevice(device) => {
                self.remote_act(serde_json::json!({"act": "remove", "device": device}));
                self.dialogs.bar = BottomBarState::None;
            }
            // The other pages' are `sheet_act`'s.
            _ => {}
        }
    }
}
