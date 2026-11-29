//! Cached display transforms only: no FFT, detector, axis or metric computation.
use eframe::egui::{self, Color32, ColorImage};
use egui_plot::{Legend, Line, MarkerShape, Plot, PlotImage, PlotPoint, PlotPoints, Points, VLine};
use radar_validation::engine::SimulationResult;

pub const DISPLAY_FLOOR_DB: f64 = -120.0;
pub const DISPLAY_CEILING_DB: f64 = 20.0;

pub struct PlotCache {
    pub adc: Vec<Vec<PlotPoint>>,
    pub ranges: Vec<Vec<PlotPoint>>,
    pub range_markers: Vec<Vec<PlotPoint>>,
    pub map_markers: Vec<PlotPoint>,
    pub truth_markers: Vec<PlotPoint>,
    pub matched_truth: Vec<PlotPoint>,
    pub missed_truth: Vec<PlotPoint>,
    pub matched_detections: Vec<PlotPoint>,
    pub false_detections: Vec<PlotPoint>,
    pub associations: Vec<Vec<PlotPoint>>,
    pub image: ColorImage,
    pub center: PlotPoint,
    pub size: [f32; 2],
}

pub fn power_db(power: f64) -> f64 {
    if power <= 0.0 {
        DISPLAY_FLOOR_DB
    } else {
        (10.0 * power.log10()).clamp(DISPLAY_FLOOR_DB, DISPLAY_CEILING_DB)
    }
}

pub fn color(db: f64) -> Color32 {
    let t = ((db - DISPLAY_FLOOR_DB) / (DISPLAY_CEILING_DB - DISPLAY_FLOOR_DB)).clamp(0.0, 1.0);
    // Fixed dark-blue -> cyan -> yellow scale; shared across all runs.
    let stops = [[8.0, 12.0, 40.0], [0.0, 180.0, 205.0], [255.0, 235.0, 65.0]];
    let segment = usize::from(t >= 0.5);
    let f = (t * 2.0 - segment as f64).clamp(0.0, 1.0);
    let channel = |i| (stops[segment][i] * (1.0 - f) + stops[segment + 1][i] * f) as u8;
    Color32::from_rgb(channel(0), channel(1), channel(2))
}

impl PlotCache {
    pub fn new(result: &SimulationResult) -> Result<Self, String> {
        let map = &result.range_doppler;
        let truth = match &result.effective_request.ground_truth {
            Some(radar_validation::engine::GroundTruth::Scene) => {
                radar_validation::detection::scene_truth(
                    &result.effective_request.radar,
                    map,
                    &result.effective_request.scene,
                )
                .map_err(|e| e.to_string())?
            }
            Some(radar_validation::engine::GroundTruth::Explicit(truth)) => truth.clone(),
            None => Vec::new(),
        };
        let truth_markers: Vec<_> = truth
            .iter()
            .map(|t| PlotPoint::new(t.apparent_range_m, t.velocity_m_s))
            .collect();
        let map_markers: Vec<_> = result
            .detection
            .detections
            .iter()
            .map(|d| PlotPoint::new(d.range_m, d.radial_velocity_m_s))
            .collect();
        let matches = result
            .metrics
            .as_ref()
            .map(|m| m.matches.as_slice())
            .unwrap_or_default();
        let matched_truth = truth_markers
            .iter()
            .enumerate()
            .filter(|(i, _)| matches.iter().any(|m| m.truth_index == *i))
            .map(|(_, p)| *p)
            .collect();
        let missed_truth = truth_markers
            .iter()
            .enumerate()
            .filter(|(i, _)| !matches.iter().any(|m| m.truth_index == *i))
            .map(|(_, p)| *p)
            .collect();
        let matched_detections = map_markers
            .iter()
            .enumerate()
            .filter(|(i, _)| matches.iter().any(|m| m.detection_index == *i))
            .map(|(_, p)| *p)
            .collect();
        let false_detections = if result.metrics.is_some() {
            map_markers
                .iter()
                .enumerate()
                .filter(|(i, _)| !matches.iter().any(|m| m.detection_index == *i))
                .map(|(_, p)| *p)
                .collect()
        } else {
            Vec::new()
        };
        let associations = matches
            .iter()
            .map(|m| vec![truth_markers[m.truth_index], map_markers[m.detection_index]])
            .collect();
        let mut ranges = Vec::new();
        let mut range_markers = Vec::new();
        if let Some(cpi) = &result.range_ffts {
            for spectrum in cpi.spectra() {
                ranges.push(
                    map.range_axis_m
                        .iter()
                        .zip(&spectrum.amplitudes)
                        .map(|(&x, &y)| PlotPoint::new(x, y))
                        .collect(),
                );
                range_markers.push(
                    result
                        .detection
                        .detections
                        .iter()
                        .filter_map(|d| {
                            spectrum
                                .amplitudes
                                .get(d.range_bin)
                                .map(|&y| PlotPoint::new(d.range_m, y))
                        })
                        .collect(),
                );
            }
        }
        let (rows, cols) = map.dimensions();
        // Image top row must be maximum +velocity; backend rows ascend in velocity.
        let pixels = map
            .coefficients
            .iter()
            .rev()
            .flat_map(|row| row.iter().map(|c| color(power_db(c.norm_sqr()))))
            .collect();
        let dx = map.range_axis_m[1] - map.range_axis_m[0];
        let dy = map.velocity_axis_m_s[1] - map.velocity_axis_m_s[0];
        Ok(Self {
            truth_markers,
            matched_truth,
            missed_truth,
            matched_detections,
            false_detections,
            associations,
            adc: result
                .adc_capture
                .as_ref()
                .map_or_else(Vec::new, |capture| {
                    capture
                        .adc
                        .chirps
                        .iter()
                        .map(|samples| {
                            samples
                                .iter()
                                .enumerate()
                                .map(|(n, &value)| {
                                    PlotPoint::new(
                                        n as f64 / capture.adc.sample_rate_hz * 1e6,
                                        value,
                                    )
                                })
                                .collect()
                        })
                        .collect()
                }),
            ranges,
            range_markers,
            map_markers,
            image: ColorImage::new([cols, rows], pixels),
            center: PlotPoint::new(
                (map.range_axis_m[0] + map.range_axis_m[cols - 1]) / 2.0,
                (map.velocity_axis_m_s[0] + map.velocity_axis_m_s[rows - 1]) / 2.0,
            ),
            // Extend half a bin at each edge so pixel centers align with backend axes.
            size: [(dx * cols as f64) as f32, (dy * rows as f64) as f32],
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    Adc,
    #[default]
    Range,
    RangeDoppler,
    Detections,
    Batch,
}

#[derive(Default)]
pub struct ViewState {
    pub selected: View,
    pub chirp: usize,
    pub adc_sample: usize,
    pub markers: bool,
    pub truth: bool,
    pub matches: bool,
    pub generation: u64,
}

pub fn adc(ui: &mut egui::Ui, cache: &PlotCache, state: &mut ViewState, result: &SimulationResult) {
    let Some(capture) = &result.adc_capture else {
        ui.label("ADC samples were not retained.");
        return;
    };
    ui.horizontal(|ui| {
        ui.label("Chirp index");
        crate::help::info(ui, "Chirp index");
        ui.add(egui::Slider::new(&mut state.chirp, 0..=cache.adc.len() - 1));
    });
    let samples = &cache.adc[state.chirp];
    state.adc_sample = state.adc_sample.min(samples.len() - 1);
    ui.horizontal(|ui| {
        ui.label("Sample index");
        crate::help::info(ui, "Sample index");
        ui.add(egui::Slider::new(
            &mut state.adc_sample,
            0..=samples.len() - 1,
        ));
    });
    let n = state.adc_sample;
    let valid = result.effective_request.radar.valid_indices();
    let code = capture.codes.as_ref().map_or_else(
        || "ideal float".into(),
        |codes| codes[state.chirp][n].to_string(),
    );
    crate::help::metric(
        ui,
        "ADC sample",
        format!(
            "Index {n}: {:.8} relative IF; code: {code}; {}",
            samples[n].y,
            if valid.contains(&n) {
                "VALID — used by FFT"
            } else {
                "discarded from FFT"
            }
        ),
    );
    crate::help::metric(
        ui,
        "Sample time",
        format!(
            "Fast time {:.6} us; physical time {:.9} s (original ramp epoch retained)",
            samples[n].x,
            capture.adc.chirp_start_times_s[state.chirp] + n as f64 / capture.adc.sample_rate_hz
        ),
    );
    ui.small(
        "Synthetic real ADC output. Red: RAW; blue: VALID. Plotting does not alter FFT input.",
    );
    Plot::new(("adc", state.generation))
        .legend(Legend::default())
        .height(ui.available_height().max(150.0))
        .x_axis_label("Fast time from ramp start [us]")
        .y_axis_label("ADC [relative IF]")
        .show(ui, |p| {
            p.line(Line::new("RAW", PlotPoints::Borrowed(samples)).color(Color32::LIGHT_RED));
            p.line(
                Line::new("VALID", PlotPoints::Borrowed(&samples[valid.clone()]))
                    .color(Color32::LIGHT_BLUE),
            );
            for edge in [valid.start, valid.end] {
                p.vline(
                    VLine::new(
                        "VALID boundary",
                        edge as f64 / capture.adc.sample_rate_hz * 1e6,
                    )
                    .color(Color32::GRAY),
                );
            }
        });
}

pub fn range(ui: &mut egui::Ui, cache: &PlotCache, state: &mut ViewState) {
    if cache.ranges.is_empty() {
        ui.label("Range FFTs were not retained.");
        return;
    }
    ui.horizontal(|ui| {
        ui.label("Chirp index");
        crate::help::info(ui, "Chirp index");
        ui.add(egui::Slider::new(
            &mut state.chirp,
            0..=cache.ranges.len() - 1,
        ));
    });
    ui.label("Linear one-sided amplitude in relative IF units. Markers project CPI detections onto this chirp's spectrum.");
    Plot::new(("range", state.generation))
        .legend(Legend::default())
        .height(ui.available_height().max(200.0))
        .x_axis_label("Apparent range [m]")
        .y_axis_label("Amplitude [relative IF]")
        .show(ui, |p| {
            p.line(Line::new(
                "Range FFT",
                PlotPoints::Borrowed(&cache.ranges[state.chirp]),
            ));
            if state.markers {
                p.points(
                    Points::new(
                        "CPI detections",
                        PlotPoints::Borrowed(&cache.range_markers[state.chirp]),
                    )
                    .radius(4.0)
                    .color(Color32::YELLOW),
                );
            }
        });
}

pub fn range_doppler(
    ui: &mut egui::Ui,
    cache: &PlotCache,
    texture: &egui::TextureHandle,
    state: &ViewState,
    result: &SimulationResult,
) {
    ui.horizontal(|ui| {
        ui.label("Relative power [dB re unit coefficient power]");
        crate::help::info(ui, "Colour scale");
    });
    ui.horizontal(|ui| {
        for db in [-120.0, -90.0, -60.0, -30.0, 0.0, 20.0] {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 0.0, color(db));
            ui.label(format!("{db:.0} dB"));
        }
    });
    let plot = Plot::new(("rd", state.generation))
        .legend(Legend::default())
        .height((ui.available_height() - 28.0).max(200.0))
        .x_axis_label("Apparent range [m]")
        .y_axis_label("Radial velocity [m/s] (+ receding)")
        .show(ui, |p| {
            p.image(PlotImage::new(
                "Relative power",
                texture.id(),
                cache.center,
                cache.size,
            ));
            if state.truth && state.markers && state.matches {
                for pair in &cache.associations {
                    p.line(
                        Line::new("Validator match", PlotPoints::Borrowed(pair))
                            .color(Color32::LIGHT_GREEN)
                            .width(2.0),
                    );
                }
            }
            if state.truth {
                p.points(
                    Points::new(
                        "Matched model target (diamond)",
                        PlotPoints::Borrowed(&cache.matched_truth),
                    )
                    .shape(MarkerShape::Diamond)
                    .filled(false)
                    .radius(8.0)
                    .color(Color32::LIGHT_GREEN),
                );
                p.points(
                    Points::new(
                        "Missed model target / FN (cross)",
                        PlotPoints::Borrowed(&cache.missed_truth),
                    )
                    .shape(MarkerShape::Cross)
                    .radius(8.0)
                    .color(Color32::YELLOW),
                );
            }
            if state.markers {
                p.points(
                    Points::new(
                        "Matched detection / TP (circle)",
                        PlotPoints::Borrowed(&cache.matched_detections),
                    )
                    .shape(MarkerShape::Circle)
                    .radius(4.5)
                    .color(Color32::WHITE),
                );
                p.points(
                    Points::new(
                        "False detection / FP (square)",
                        PlotPoints::Borrowed(&cache.false_detections),
                    )
                    .shape(MarkerShape::Square)
                    .radius(6.0)
                    .color(Color32::LIGHT_RED),
                );
                if result.metrics.is_none() {
                    p.points(
                        Points::new(
                            "Detections without reference",
                            PlotPoints::Borrowed(&cache.map_markers),
                        )
                        .radius(4.5),
                    );
                }
            }
            p.pointer_coordinate()
        });
    if let Some(point) = plot.inner {
        let map = &result.range_doppler;
        let nearest = |axis: &[f64], value: f64| {
            axis.iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| (*a - value).abs().total_cmp(&(*b - value).abs()))
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        let r = nearest(&map.range_axis_m, point.x);
        let d = nearest(&map.velocity_axis_m_s, point.y);
        let power = map.coefficients[d][r].norm_sqr();
        ui.horizontal(|ui| {
            crate::help::info(ui, "Map cursor");
            ui.small(format!("Nearest bin: R={:.3} m, v={:.3} m/s, row={d}, range bin={r}, power={power:.5e}, display={:.2} dB", map.range_axis_m[r], map.velocity_axis_m_s[d], power_db(power)));
        });
    }
}
