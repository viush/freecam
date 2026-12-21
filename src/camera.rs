//! Pure-Rust camera state, free-flight kinematics, angle wrapping, and interpolation.

pub const MOD_ID: &str = "freecam";

/// Default flight speed in blocks per tick when `speed_multiplier == 1.0`.
/// At 20 TPS, 0.55 blocks/tick = 11 blocks/second (matches Minecraft creative sprint feel).
pub const BASE_BLOCKS_PER_TICK: f64 = 0.55;
pub const MIN_SPEED_MULT: f64 = 0.2;
pub const MAX_SPEED_MULT: f64 = 8.0;
pub const SCROLL_STEP_FACTOR: f64 = 1.15;

#[derive(Clone, Copy, Debug)]
pub struct FreecamSettings {
    pub base_speed: f64,
    pub sprint_multiplier: f64,
    pub smooth_movement: bool,
    pub pitch_flight: bool,
    pub clear_fluid_fog: bool,
    pub hide_hand: bool,
    pub show_hud: bool,
}

impl Default for FreecamSettings {
    fn default() -> Self {
        Self {
            base_speed: 1.0,
            sprint_multiplier: 2.5,
            smooth_movement: true,
            pitch_flight: false,
            clear_fluid_fog: true,
            hide_hand: true,
            show_hud: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FlightInput {
    pub forward: bool,
    pub backward: bool,
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub sprint: bool,
}

impl FlightInput {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Debug)]
pub struct FreecamState {
    pub active: bool,
    pub settings_loaded: bool,
    pub settings: FreecamSettings,

    /// Player's body orientation captured when entering Freecam so the real
    /// player stays aimed in its original direction.
    pub saved_yaw: f32,
    pub saved_pitch: f32,
    pub pending_restore_rotation: bool,

    /// Last raw player rotation observed from the engine, used to compute
    /// frame-accurate mouse look deltas without drifting.
    pub last_raw_yaw: f32,
    pub last_raw_pitch: f32,

    /// Detached camera state (interpolated between `prev_pos` and `pos`).
    pub prev_pos: [f64; 3],
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,

    /// Live scroll-adjusted flight speed multiplier (persisted until reset/exit).
    pub speed_mult: f64,

    /// Raw movement keys captured before zeroing the player's own movement.
    pub input: FlightInput,
}

impl Default for FreecamState {
    fn default() -> Self {
        Self {
            active: false,
            settings_loaded: false,
            settings: FreecamSettings::default(),
            saved_yaw: 0.0,
            saved_pitch: 0.0,
            pending_restore_rotation: false,
            last_raw_yaw: 0.0,
            last_raw_pitch: 0.0,
            prev_pos: [0.0; 3],
            pos: [0.0; 3],
            vel: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            speed_mult: 1.0,
            input: FlightInput::default(),
        }
    }
}

/// Normalizes raw `CameraPoseEvent` angles back to player-space look angles.
/// In third-person front view (`F5` twice), Minecraft adds 180° to camera yaw
/// and negates camera pitch.
pub fn normalize_camera_angles(yaw: f32, pitch: f32, is_third_person_front: bool) -> (f32, f32) {
    if is_third_person_front {
        (yaw - 180.0, -pitch)
    } else {
        (yaw, pitch)
    }
}

/// Wraps an angle delta in degrees into `[-180.0, 180.0]`.
pub fn wrap_delta_deg(delta: f32) -> f32 {
    if !delta.is_finite() {
        return 0.0;
    }
    let mut d = (delta + 180.0).rem_euclid(360.0) - 180.0;
    if d <= -180.0 {
        d += 360.0;
    }
    d
}

/// Linearly interpolates two 3D positions by `partial` clamped to `[0.0, 1.0]`.
pub fn lerp_pos(prev: [f64; 3], curr: [f64; 3], partial: f32) -> [f64; 3] {
    let t = partial.clamp(0.0, 1.0) as f64;
    [
        prev[0] + (curr[0] - prev[0]) * t,
        prev[1] + (curr[1] - prev[1]) * t,
        prev[2] + (curr[2] - prev[2]) * t,
    ]
}

/// Adjusts speed multiplier smoothly based on mouse wheel scroll Y.
pub fn adjust_speed(current: f64, scroll_y: f64) -> f64 {
    if !scroll_y.is_finite() || scroll_y == 0.0 {
        return current.clamp(MIN_SPEED_MULT, MAX_SPEED_MULT);
    }
    let factor = SCROLL_STEP_FACTOR.powf(scroll_y.clamp(-4.0, 4.0));
    (current * factor).clamp(MIN_SPEED_MULT, MAX_SPEED_MULT)
}

/// Computes the world-space target velocity vector (blocks/tick) for Minecraft's
/// yaw/pitch convention:
/// - yaw = 0 faces +Z (South), yaw = 90 faces -X (West), yaw = 180 faces -Z (North), yaw = -90 faces +X (East)
/// - pitch = -90 faces straight up (+Y), pitch = +90 faces straight down (-Y)
pub fn compute_target_velocity(
    yaw_deg: f32,
    pitch_deg: f32,
    input: FlightInput,
    speed_mult: f64,
    sprint_multiplier: f64,
    pitch_flight: bool,
) -> [f64; 3] {
    let fwd_axis = (input.forward as i32 - input.backward as i32) as f64;
    let strafe_axis = (input.right as i32 - input.left as i32) as f64;
    let vert_axis = (input.up as i32 - input.down as i32) as f64;

    let yaw = (yaw_deg as f64).to_radians();
    let pitch = (pitch_deg as f64).to_radians();

    // Forward direction matching Minecraft's look vector.
    let (fx, fy, fz) = if pitch_flight {
        let cp = pitch.cos();
        (-yaw.sin() * cp, -pitch.sin(), yaw.cos() * cp)
    } else {
        (-yaw.sin(), 0.0, yaw.cos())
    };

    // Right vector is always horizontal (perpendicular to horizontal forward, pointing right on screen).
    // For yaw = 0 (facing +Z), screen right is -X.
    let rx = -yaw.cos();
    let rz = -yaw.sin();

    let mut dx = fx * fwd_axis + rx * strafe_axis;
    let mut dy = fy * fwd_axis + vert_axis;
    let mut dz = fz * fwd_axis + rz * strafe_axis;

    let len_sq = dx * dx + dy * dy + dz * dz;
    if len_sq > 1.0 {
        let inv = 1.0 / len_sq.sqrt();
        dx *= inv;
        dy *= inv;
        dz *= inv;
    }

    let boost = if input.sprint {
        sprint_multiplier.max(1.0)
    } else {
        1.0
    };
    let speed = BASE_BLOCKS_PER_TICK * speed_mult.clamp(MIN_SPEED_MULT, MAX_SPEED_MULT) * boost;

    [dx * speed, dy * speed, dz * speed]
}

impl FreecamState {
    pub fn enter(&mut self, eye_pos: [f64; 3], yaw: f32, pitch: f32) {
        self.active = true;
        self.pending_restore_rotation = false;
        self.saved_yaw = yaw;
        self.saved_pitch = pitch;
        self.last_raw_yaw = yaw;
        self.last_raw_pitch = pitch;
        self.prev_pos = eye_pos;
        self.pos = eye_pos;
        self.vel = [0.0; 3];
        self.yaw = yaw;
        self.pitch = pitch.clamp(-90.0, 90.0);
        self.speed_mult = self.settings.base_speed.clamp(MIN_SPEED_MULT, MAX_SPEED_MULT);
        self.input.clear();
    }

    pub fn exit(&mut self) {
        if self.active {
            self.active = false;
            self.pending_restore_rotation = true;
            self.vel = [0.0; 3];
            self.input.clear();
        }
    }

    /// Accumulates mouse look delta from the engine's raw player angles.
    pub fn apply_raw_look_delta(&mut self, raw_yaw: f32, raw_pitch: f32) {
        if !raw_yaw.is_finite() || !raw_pitch.is_finite() {
            return;
        }
        let dyaw = wrap_delta_deg(raw_yaw - self.last_raw_yaw);
        let dpitch = raw_pitch - self.last_raw_pitch;
        self.yaw += dyaw;
        self.pitch = (self.pitch + dpitch).clamp(-90.0, 90.0);
        self.last_raw_yaw = raw_yaw;
        self.last_raw_pitch = raw_pitch;
    }

    /// Resets the baseline raw angles after restoring the player's body rotation.
    pub fn reset_raw_look_baseline(&mut self, raw_yaw: f32, raw_pitch: f32) {
        self.last_raw_yaw = raw_yaw;
        self.last_raw_pitch = raw_pitch;
    }

    /// Advances free-flight physics by one client tick (20 TPS).
    pub fn tick(&mut self) {
        self.prev_pos = self.pos;
        if !self.active {
            return;
        }

        let target = compute_target_velocity(
            self.yaw,
            self.pitch,
            self.input,
            self.speed_mult,
            self.settings.sprint_multiplier,
            self.settings.pitch_flight,
        );

        if self.settings.smooth_movement {
            // Smooth acceleration & exponential glide damping.
            let accel = if target[0] != 0.0 || target[1] != 0.0 || target[2] != 0.0 {
                0.42
            } else {
                0.35
            };
            for i in 0..3 {
                self.vel[i] += (target[i] - self.vel[i]) * accel;
                if self.vel[i].abs() < 1e-4 {
                    self.vel[i] = 0.0;
                }
            }
        } else {
            self.vel = target;
        }

        self.pos[0] += self.vel[0];
        self.pos[1] += self.vel[1];
        self.pos[2] += self.vel[2];
    }

    pub fn interpolated_pos(&self, partial: f32) -> [f64; 3] {
        lerp_pos(self.prev_pos, self.pos, partial)
    }

    pub fn reset_speed(&mut self) {
        self.speed_mult = self.settings.base_speed.clamp(MIN_SPEED_MULT, MAX_SPEED_MULT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn wrap_delta_handles_seam() {
        assert!((wrap_delta_deg(350.0) - (-10.0)).abs() < 1e-4);
        assert!((wrap_delta_deg(-350.0) - 10.0).abs() < 1e-4);
        assert!((wrap_delta_deg(179.0 - (-179.0)) - (-2.0)).abs() < 1e-4);
        assert!((wrap_delta_deg(f32::NAN)).abs() < 1e-6);
    }

    #[test]
    fn forward_matches_minecraft_yaw() {
        let fwd = FlightInput {
            forward: true,
            ..Default::default()
        };
        let v_south = compute_target_velocity(0.0, 0.0, fwd, 1.0, 2.5, false);
        assert!(approx(v_south[0], 0.0));
        assert!(approx(v_south[1], 0.0));
        assert!(approx(v_south[2], BASE_BLOCKS_PER_TICK));

        let v_west = compute_target_velocity(90.0, 0.0, fwd, 1.0, 2.5, false);
        assert!(approx(v_west[0], -BASE_BLOCKS_PER_TICK));
        assert!(approx(v_west[1], 0.0));
        assert!(approx(v_west[2], 0.0));

        let v_north = compute_target_velocity(180.0, 0.0, fwd, 1.0, 2.5, false);
        assert!(approx(v_north[0], 0.0));
        assert!(approx(v_north[2], -BASE_BLOCKS_PER_TICK));
    }

    #[test]
    fn right_strafe_matches_screen_right() {
        let right = FlightInput {
            right: true,
            ..Default::default()
        };
        // Facing +Z (south), screen right is -X (west).
        let v = compute_target_velocity(0.0, 0.0, right, 1.0, 2.5, false);
        assert!(approx(v[0], -BASE_BLOCKS_PER_TICK));
        assert!(approx(v[2], 0.0));
    }

    #[test]
    fn pitch_flight_moves_vertically_when_enabled() {
        let fwd = FlightInput {
            forward: true,
            ..Default::default()
        };
        // Looking straight up in Minecraft is pitch = -90.
        let v_pitch = compute_target_velocity(0.0, -90.0, fwd, 1.0, 2.5, true);
        assert!(approx(v_pitch[1], BASE_BLOCKS_PER_TICK));
        assert!(v_pitch[2].abs() < 1e-6);

        // With pitch_flight disabled, looking up still flies horizontally.
        let v_flat = compute_target_velocity(0.0, -90.0, fwd, 1.0, 2.5, false);
        assert!(approx(v_flat[1], 0.0));
        assert!(approx(v_flat[2], BASE_BLOCKS_PER_TICK));
    }

    #[test]
    fn diagonal_input_is_normalized() {
        let diag = FlightInput {
            forward: true,
            right: true,
            up: true,
            ..Default::default()
        };
        let v = compute_target_velocity(0.0, 0.0, diag, 1.0, 2.5, false);
        let mag = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        assert!(approx(mag, BASE_BLOCKS_PER_TICK));
    }

    #[test]
    fn scroll_speed_clamps_bounds() {
        assert!(adjust_speed(1.0, 1.0) > 1.0);
        assert!(adjust_speed(1.0, -1.0) < 1.0);
        assert!(approx(adjust_speed(MAX_SPEED_MULT, 10.0), MAX_SPEED_MULT));
        assert!(approx(adjust_speed(MIN_SPEED_MULT, -10.0), MIN_SPEED_MULT));
    }

    #[test]
    fn enter_look_tick_and_exit_lifecycle() {
        let mut s = FreecamState::default();
        s.settings.smooth_movement = false;
        s.enter([10.0, 64.0, 20.0], 0.0, 0.0);
        assert!(s.active);

        s.apply_raw_look_delta(15.0, -10.0);
        assert!((s.yaw - 15.0).abs() < 1e-4);
        assert!((s.pitch - (-10.0)).abs() < 1e-4);

        // Resetting baseline after restoring player body rotation must not shift camera.
        s.reset_raw_look_baseline(0.0, 0.0);
        s.apply_raw_look_delta(5.0, 2.0);
        assert!((s.yaw - 20.0).abs() < 1e-4);
        assert!((s.pitch - (-8.0)).abs() < 1e-4);

        s.input.up = true;
        s.tick();
        assert!(approx(s.pos[1], 64.0 + BASE_BLOCKS_PER_TICK));
        let mid = s.interpolated_pos(0.5);
        assert!(approx(mid[1], 64.0 + BASE_BLOCKS_PER_TICK * 0.5));

        s.exit();
        assert!(!s.active);
        assert!(s.pending_restore_rotation);
    }

    #[test]
    fn normalize_angles_unflips_front_view() {
        let (y, p) = normalize_camera_angles(180.0, -25.0, true);
        assert!((y - 0.0).abs() < 1e-4);
        assert!((p - 25.0).abs() < 1e-4);

        let (y2, p2) = normalize_camera_angles(45.0, 10.0, false);
        assert!((y2 - 45.0).abs() < 1e-4);
        assert!((p2 - 10.0).abs() < 1e-4);
    }

    #[test]
    fn smooth_movement_glides_to_stop() {
        let mut s = FreecamState::default();
        s.settings.smooth_movement = true;
        s.enter([0.0, 70.0, 0.0], 0.0, 0.0);
        s.input.forward = true;
        s.tick();
        assert!(s.vel[2] > 0.0 && s.vel[2] < BASE_BLOCKS_PER_TICK);
        s.input.forward = false;
        let v_before = s.vel[2];
        s.tick();
        assert!(s.vel[2] > 0.0 && s.vel[2] < v_before);
    }
}
