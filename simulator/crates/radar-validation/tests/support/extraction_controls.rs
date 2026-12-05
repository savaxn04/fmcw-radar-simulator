use radar_model::{
    noise::Awgn,
    scene::{RelativeAmplitude, SceneTarget},
    waveform::RampDirection,
};
use radar_validation::{engine::SimulationRequest, presets::built_in_scenario};

// Independent positions/phases/seeds; never modifies the accepted suite.
pub fn controls() -> Vec<(String, SimulationRequest)> {
    let base = built_in_scenario("s7-clean-single").unwrap().request;
    let dr = base.radar.range_bin_spacing_m();
    let dv = base.radar.velocity_bin_spacing_m_s();
    let make = |r: f64, v: f64, a: f64, p: f64| {
        let mut t = SceneTarget::new(r * dr, v * dv, RelativeAmplitude::new(a).unwrap());
        t.reflection_phase_rad = p;
        t
    };
    let mut cases = Vec::new();
    for direction in [RampDirection::Up, RampDirection::Down] {
        for (j, offset) in [0.0, 0.23, 0.5, 0.77].into_iter().enumerate() {
            let mut q = base.clone();
            q.direction = direction;
            q.scene.targets = vec![make(411.0 + offset, 3.0 + offset, 0.6, j as f64 * 0.7)];
            cases.push((format!("single-{direction:?}-{j}"), q));
        }
        for axis in ["range", "doppler"] {
            for (j, phase) in [0.0, std::f64::consts::FRAC_PI_2, std::f64::consts::PI, 4.7]
                .into_iter()
                .enumerate()
            {
                let mut q = base.clone();
                q.direction = direction;
                q.scene.targets = if axis == "range" {
                    vec![make(411.0, 0.0, 0.6, 0.0), make(412.0, 0.0, 0.6, phase)]
                } else {
                    vec![make(411.0, 3.0, 0.6, 0.0), make(411.0, 4.0, 0.6, phase)]
                };
                cases.push((format!("pair-{axis}-{direction:?}-{j}"), q));
            }
        }
    }
    for (j, amplitude) in [0.3, 0.06, 0.006].into_iter().enumerate() {
        let mut q = base.clone();
        q.scene.targets = vec![make(411.0, 0.0, 0.6, 0.2), make(412.0, 0.0, amplitude, 1.3)];
        cases.push((format!("weak-near-strong-{j}"), q));
    }
    let mut q = base.clone();
    q.scene.targets = vec![
        make(411.0, 0.0, 0.6, 0.0),
        make(412.0, 0.0, 0.4, 1.3),
        make(414.0, 0.0, 0.25, 2.1),
    ];
    cases.push(("third-near-pair".into(), q));
    // Wrap boundary single and pair. Aliased physical velocities are intentional.
    for count in [1, 2] {
        let mut q = base.clone();
        q.scene.targets = vec![make(411.0, 31.0, 0.6, 0.3)];
        if count == 2 {
            q.scene.targets.push(make(411.0, -32.0, 0.6, 1.2));
        }
        cases.push((format!("wrap-{count}"), q));
    }
    for seed in 0xDEC05001..0xDEC05009 {
        for amplitude in [0.0, 0.003, 0.01] {
            let mut q = base.clone();
            q.scene.targets = if amplitude == 0.0 {
                vec![]
            } else {
                vec![make(411.37, 3.23, amplitude, 0.8)]
            };
            q.acquisition.noise = Some(Awgn::new(0.2, seed).unwrap());
            cases.push((format!("noise-{seed}-{amplitude}"), q));
        }
    }
    cases
}
