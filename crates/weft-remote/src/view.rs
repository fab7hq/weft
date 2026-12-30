//! What `weft remote` shows in the desktop app's Remote view (remote.md §12),
//! published to the daemon, which relays it to every client.

use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct View {
    /// No tunnel is chosen: the adapters to choose from,
    /// `[{id, title, note, guide}]`.
    pub choose: Option<Vec<Value>>,
    /// The chosen tunnel's program was not found: `{id, title, program,
    /// guide}`; installing it is the person's.
    pub missing: Option<Value>,
    /// What the tunnel can see, from its adapter, said wherever it is on.
    pub note: Option<String>,
    /// Signing in: the code and where to enter it.
    pub signing_in: Option<(String, String)>,
    /// Why the last sign-in did not finish.
    pub failed: Option<String>,
    /// Joined to this login.
    pub login: Option<String>,
    pub address: Option<String>,
    /// The tunnel is up.
    pub up: bool,
    /// Weft's own answer came back through its address.
    pub answers: bool,
    /// Since when, in milliseconds, the tunnel's provider is late to publish
    /// an address: none until one is published.
    pub late: Option<i64>,
    /// The devices allowed here.
    pub devices: Vec<Value>,
    /// A device asking to be allowed: `{device, name, login}`.
    pub asking: Option<Value>,
    /// The tunnel has no address yet: the last line its program said, or
    /// why it ended.
    pub tunnel_why: Option<String>,
    /// The chosen tunnel's name, whose words `tunnel_why` are.
    pub tunnel_title: Option<String>,
    /// More than one tunnel adapter is installed: the tunnel may be changed.
    pub can_change_tunnel: bool,
    /// Choosing again: the adapter chosen until now.
    pub chosen: Option<String>,
}

impl View {
    pub fn json(&self) -> Value {
        let state = if self.choose.is_some() {
            "choose"
        } else if self.missing.is_some() {
            "not_installed"
        } else if self.signing_in.is_some() {
            "signing_in"
        } else if self.login.is_none() {
            "signed_out"
        } else {
            "on"
        };
        let mut v = json!({"state": state});
        if let Some((code, url)) = &self.signing_in {
            v["code"] = json!(code);
            v["url"] = json!(url);
        }
        if let Some(why) = &self.failed {
            v["failed"] = json!(why);
        }
        if let Some(tunnels) = &self.choose {
            v["tunnels"] = json!(tunnels);
            if let Some(id) = &self.chosen {
                v["chosen"] = json!(id);
            }
        }
        if let (Some(why), false) = (&self.tunnel_why, self.up) {
            v["tunnel_why"] = json!(why);
            if let Some(title) = &self.tunnel_title {
                v["tunnel_title"] = json!(title);
            }
        }
        if self.can_change_tunnel && matches!(state, "on" | "not_installed" | "signed_out") {
            v["can_change_tunnel"] = json!(true);
        }
        if let (Some(tunnel), "not_installed") = (&self.missing, state) {
            v["tunnel"] = tunnel.clone();
        }
        if state == "on" {
            v["login"] = json!(self.login);
            v["address"] = json!(self.address);
            v["tunnel"] = json!(if self.up { "up" } else { "starting" });
            if self.up && self.answers {
                v["answers"] = json!(true);
            }
            if let Some(since) = self.late {
                v["tunnel"] = json!("late");
                v["late_since"] = json!(since);
                v["tunnel_title"] = json!(self.tunnel_title);
            }
            if let Some(note) = &self.note {
                v["note"] = json!(note);
            }
            v["devices"] = json!(self.devices);
        }
        if let Some(asking) = &self.asking {
            v["asking"] = asking.clone();
        }
        v
    }
}
