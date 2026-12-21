//! Freecam: Horizon client mod port of the classic detached free-flying camera.
//!
//! Controls:
//! - `F4` — Toggle Freecam on/off
//! - `W`/`A`/`S`/`D` — Fly horizontally (or along look vector when Pitch-Based Flight is enabled)
//! - `Space` / `Shift` — Fly up / down
//! - `Ctrl` (Sprint) — Speed boost
//! - `Mouse Wheel` — Adjust flight speed (0.2x – 8.0x)
//! - `R` — Reset flight speed to configured base speed

mod camera;

use camera::{FreecamState, MOD_ID, adjust_speed, normalize_camera_angles};
use mod_api::{
    CameraPoseEvent, CameraSubmersionEvent, CameraType, ClientHost, ClientTickPostEvent,
    ClientTickPreEvent, DrawContext, EntityRef, Flow, FogType, GuiRenderPostEvent, Hooks,
    InputKeyEvent, InteractionKeyMappingTriggeredEvent, KeyAction, KeyMappingPreEvent,
    MouseScrollingEvent, MovementInputEvent, Registrar, RegistrationContext, RenderHandEvent,
    SettingChangedEvent, SettingSpec,
};
use std::sync::Mutex;

#[derive(Default)]
struct Mod {
    state: Mutex<FreecamState>,
    saved_camera_type: Mutex<Option<CameraType>>,
}

fn reg_toggle(reg: &mut dyn Registrar, key: &str, default: bool) {
    let spec = SettingSpec::toggle(key, format!("{}.setting.{}", MOD_ID, key), default)
        .tooltip(format!("{}.setting.{}.tooltip", MOD_ID, key));
    let _ = reg.register_setting(spec);
}

fn sync_settings(host: &dyn ClientHost, s: &mut FreecamState) {
    if let Some(v) = host.setting(MOD_ID, "base_speed").and_then(|s| s.parse::<f64>().ok()) {
        s.settings.base_speed = v;
        if !s.active {
            s.speed_mult = v;
        }
    }
    if let Some(v) = host.setting(MOD_ID, "sprint_multiplier").and_then(|s| s.parse::<f64>().ok()) {
        s.settings.sprint_multiplier = v;
    }
    if let Some(v) = host.setting(MOD_ID, "smooth_movement") {
        s.settings.smooth_movement = v == "true";
    }
    if let Some(v) = host.setting(MOD_ID, "pitch_flight") {
        s.settings.pitch_flight = v == "true";
    }
    if let Some(v) = host.setting(MOD_ID, "clear_fluid_fog") {
        s.settings.clear_fluid_fog = v == "true";
    }
    if let Some(v) = host.setting(MOD_ID, "hide_hand") {
        s.settings.hide_hand = v == "true";
    }
    if let Some(v) = host.setting(MOD_ID, "show_hud") {
        s.settings.show_hud = v == "true";
    }
    s.settings_loaded = true;
}

fn draw_hud(draw: &mut dyn DrawContext, s: &FreecamState) {
    if !s.active || !s.settings.show_hud {
        return;
    }
    let [sw, _sh] = draw.size();

    let badge = "FREECAM";
    let info = format!(
        "  {:.1}x  |  {:.0}, {:.0}, {:.0}",
        s.speed_mult, s.pos[0], s.pos[1], s.pos[2]
    );
    let full_w = draw.text_width(badge) + draw.text_width(&info);
    let pad_x = 8.0;
    let box_w = full_w + pad_x * 2.0;
    let box_h = 16.0;
    let x = (sw - box_w) * 0.5;
    let y = 10.0;

    // Subtle dark pill with cyan accent border.
    draw.fill([x - 1.0, y - 1.0, box_w + 2.0, box_h + 2.0], 0xD035_C2FF);
    draw.fill([x, y, box_w, box_h], 0xD810_141A);
    draw.text(badge, [x + pad_x, y + 4.0], 0xFF4F_D6FF, true);
    let info_x = x + pad_x + draw.text_width(badge);
    draw.text(&info, [info_x, y + 4.0], 0xFFE8_EEF5, true);

    let hint = "Scroll: Speed  |  R: Reset  |  F4: Exit";
    let hw = draw.text_width(hint);
    let hx = (sw - hw) * 0.5;
    draw.text(hint, [hx, y + box_h + 3.0], 0xB8C8_D2DC, true);
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, reg: &mut dyn Registrar, _: &RegistrationContext) {
        let _ = reg.register_setting(
            SettingSpec::range(
                "base_speed",
                format!("{}.setting.base_speed", MOD_ID),
                0.2,
                5.0,
                0.1,
                1.0,
            )
            .tooltip(format!("{}.setting.base_speed.tooltip", MOD_ID)),
        );
        let _ = reg.register_setting(
            SettingSpec::range(
                "sprint_multiplier",
                format!("{}.setting.sprint_multiplier", MOD_ID),
                1.5,
                6.0,
                0.5,
                2.5,
            )
            .tooltip(format!("{}.setting.sprint_multiplier.tooltip", MOD_ID)),
        );
        reg_toggle(reg, "smooth_movement", true);
        reg_toggle(reg, "pitch_flight", false);
        reg_toggle(reg, "clear_fluid_fog", true);
        reg_toggle(reg, "hide_hand", true);
        reg_toggle(reg, "show_hud", true);
    }

    fn setting_changed(&self, host: &mut dyn ClientHost, event: &mut SettingChangedEvent<'_>) {
        if event.mod_id == MOD_ID {
            let mut s = self.state.lock().unwrap();
            sync_settings(host, &mut s);
        }
    }

    fn input_key(&self, host: &mut dyn ClientHost, event: &mut InputKeyEvent<'_>) {
        if event.action != KeyAction::Press || !host.playing() || host.mod_screen().is_some() {
            return;
        }
        match event.key.as_ref() {
            "key.keyboard.f4" => {
                if !host.on(MOD_ID) {
                    return;
                }
                let already_active = self.state.lock().unwrap().active;
                if already_active {
                    let (yaw, pitch) = {
                        let mut s = self.state.lock().unwrap();
                        s.exit();
                        s.pending_restore_rotation = false;
                        (s.saved_yaw, s.saved_pitch)
                    };
                    let _ = host.set_local_rotation(yaw, pitch);
                    if let Some(prev_cam) = self.saved_camera_type.lock().unwrap().take() {
                        host.set_camera_type(prev_cam);
                    }
                } else if let Some(player) = host.local_player() {
                    let ent: EntityRef = player.into();
                    let eye = ent.eye_position(host).or_else(|| {
                        ent.position(host).map(|p| [p[0], p[1] + 1.62, p[2]])
                    });
                    if let Some(eye_pos) = eye {
                        let [yaw, pitch] = ent.rotation(host).unwrap_or([0.0, 0.0]);
                        let prev_cam = host.camera_type();
                        *self.saved_camera_type.lock().unwrap() = Some(prev_cam);
                        if prev_cam == CameraType::FirstPerson {
                            host.set_camera_type(CameraType::ThirdPersonBack);
                        }
                        let mut s = self.state.lock().unwrap();
                        if !s.settings_loaded {
                            sync_settings(host, &mut s);
                        }
                        s.enter(eye_pos, yaw, pitch);
                    }
                }
            }
            "key.keyboard.r" => {
                let mut s = self.state.lock().unwrap();
                if s.active {
                    s.reset_speed();
                }
            }
            _ => {}
        }
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        if !host.playing() {
            let mut s = self.state.lock().unwrap();
            if s.active {
                s.exit();
                s.pending_restore_rotation = false;
            }
            return;
        }

        let (restore, saved_rot, is_active) = {
            let mut s = self.state.lock().unwrap();
            if !s.settings_loaded {
                sync_settings(host, &mut s);
            }
            if !host.on(MOD_ID) && s.active {
                s.exit();
            }
            let r = s.pending_restore_rotation;
            s.pending_restore_rotation = false;
            (r, (s.saved_yaw, s.saved_pitch), s.active)
        };

        if restore {
            let _ = host.set_local_rotation(saved_rot.0, saved_rot.1);
            if let Some(prev_cam) = self.saved_camera_type.lock().unwrap().take() {
                host.set_camera_type(prev_cam);
            }
            return;
        }

        if is_active {
            // Fold any mouse turn that happened since the last frame, then pin
            // the player's body back to its saved orientation before packets send.
            if let Some(player) = host.local_player() {
                let ent: EntityRef = player.into();
                if let Some([raw_yaw, raw_pitch]) = ent.rotation(host) {
                    let mut s = self.state.lock().unwrap();
                    s.apply_raw_look_delta(raw_yaw, raw_pitch);
                    s.reset_raw_look_baseline(saved_rot.0, saved_rot.1);
                }
            }
            let _ = host.set_local_rotation(saved_rot.0, saved_rot.1);
        }
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if !host.playing() {
            return;
        }
        self.state.lock().unwrap().tick();
    }

    fn movement_input(&self, host: &dyn ClientHost, event: &mut MovementInputEvent) {
        if !host.playing() {
            return;
        }
        let mut s = self.state.lock().unwrap();
        if !s.active {
            return;
        }
        s.input.forward = event.forward_key;
        s.input.backward = event.backward_key;
        s.input.left = event.left_key;
        s.input.right = event.right_key;
        s.input.up = event.jump;
        s.input.down = event.sneak;
        s.input.sprint = event.sprint;

        // Freeze the real player in place while flying the detached camera.
        event.forward = 0.0;
        event.strafe = 0.0;
        event.forward_key = false;
        event.backward_key = false;
        event.left_key = false;
        event.right_key = false;
        event.jump = false;
        event.sneak = false;
        event.sprint = false;
    }

    fn mouse_scrolling(&self, host: &mut dyn ClientHost, event: &mut MouseScrollingEvent) -> Flow {
        if !host.playing() || host.mod_screen().is_some() {
            return Flow::Continue;
        }
        let mut s = self.state.lock().unwrap();
        if !s.active {
            return Flow::Continue;
        }
        if event.scroll[1] != 0.0 {
            s.speed_mult = adjust_speed(s.speed_mult, event.scroll[1]);
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn key_mapping_pre(
        &self,
        host: &mut dyn ClientHost,
        event: &mut KeyMappingPreEvent<'_>,
    ) -> Flow {
        if !host.playing() || !event.pressed {
            return Flow::Continue;
        }
        if self.state.lock().unwrap().active && event.mapping == "key.drop" {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn interaction_key_mapping_triggered(
        &self,
        host: &mut dyn ClientHost,
        event: &mut InteractionKeyMappingTriggeredEvent,
    ) -> Flow {
        if !host.playing() {
            return Flow::Continue;
        }
        if self.state.lock().unwrap().active {
            event.cancelled = true;
            event.swing_hand = false;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn camera_pose(&self, host: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
        if !host.playing() {
            return;
        }
        let mut s = self.state.lock().unwrap();
        if !s.active {
            return;
        }
        // Prefer the true player rotation so 3rd-person back/front interpolation
        // and front-view yaw/pitch flipping never cause snaps or jitter.
        let (raw_yaw, raw_pitch) = if let Some(rot) = host
            .local_player()
            .and_then(|p| EntityRef::from(p).rotation(host))
        {
            (rot[0], rot[1])
        } else {
            let is_front = host.camera_type() == CameraType::ThirdPersonFront;
            normalize_camera_angles(event.yaw, event.pitch, is_front)
        };
        s.apply_raw_look_delta(raw_yaw, raw_pitch);
        let pos = s.interpolated_pos(event.partial);
        *event.position = pos;
        event.yaw = s.yaw;
        event.pitch = s.pitch;
    }

    fn camera_submersion(&self, host: &dyn ClientHost, event: &mut CameraSubmersionEvent<'_>) {
        if !host.playing() {
            return;
        }
        let s = self.state.lock().unwrap();
        if s.active && s.settings.clear_fluid_fog {
            *event.fog_type = FogType::Atmospheric;
        }
    }

    fn render_hand(&self, host: &dyn ClientHost, event: &mut RenderHandEvent<'_, '_>) -> Flow {
        if !host.playing() {
            return Flow::Continue;
        }
        let s = self.state.lock().unwrap();
        if s.active && s.settings.hide_hand {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn gui_render_post(&self, host: &dyn ClientHost, event: &mut GuiRenderPostEvent<'_>) {
        if event.gui_hidden || !host.playing() || host.mod_screen().is_some() {
            return;
        }
        let s = self.state.lock().unwrap();
        draw_hud(&mut *event.batch, &s);
    }
}
