//! Iterative candidate finishing of proven residual points on one stock patch.
//! This is an internal planner, not a complete or export-ready CAM operation.
use super::{
    compensated_path::{
        propose_residual_bridge_candidate, propose_residual_spot_candidate, CompensationSettings,
    },
    contact::{BottomProfile, DepthField},
    coverage::{CoverageCheck, CoverageLimit, CoverageSettings},
    residual_witness::ResidualSweep,
    stock_column::{SolidPatchCoverage, StockColumnAuditor, StockColumnCheck, StockColumnSettings},
    upper_patch::UpperPatch,
};
use crate::{Tool, Toolpath, ToolpathProcess};
use anyhow::{ensure, Result};

#[derive(Debug, Clone, Copy)]
pub struct ResidualFinishSettings {
    pub stock: StockColumnSettings,
    pub coverage: CoverageSettings,
    pub compensation: CompensationSettings,
    pub max_spots: usize,
    pub max_total_moves: usize,
    /// If set, connect consecutive residual locations with a checked cutting
    /// pass at this feed; otherwise use isolated axial passes.
    pub bridge_feed: Option<f64>,
    /// Optional tighter residual threshold used to find additional passes when
    /// acceptance is not yet proven. Must be below the acceptance tolerance.
    pub planning_residual_mm: Option<f64>,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ResidualFinishState {
    /// Only the supplied patch is covered, conditional on the supplied prior
    /// motion and stock snapshot. This does not certify fixtures or NC.
    PatchCovered {
        residual_upper_mm: f64,
    },
    SpotLimit {
        xy: [f64; 2],
        residual_lower_mm: f64,
        threshold_mm: f64,
    },
    CoverageInconclusive {
        examined_cells: usize,
        pose_queries: usize,
        reason: CoverageLimit,
    },
    StockNotProven(StockColumnCheck),
}
#[derive(Debug, Clone)]
pub struct ResidualFinishPlan {
    pub spots: Vec<Toolpath>,
    pub state: ResidualFinishState,
    pub contact_queries: usize,
    pub sweep_queries: usize,
    pub examined_cells: usize,
}

/// Limits for an experimental whole-region second-tool finishing pass.
#[derive(Debug, Clone, Copy)]
pub struct RegionFinishSettings {
    pub stock: StockColumnSettings,
    pub coverage: CoverageSettings,
    pub compensation: CompensationSettings,
    pub refinement: super::stock_column::PatchRefinementSettings,
    pub max_patches: usize,
    pub max_fan_triangles: usize,
    pub max_moves: usize,
    pub max_spots: usize,
    /// Maximum XY samples per audit when the region audit is inconclusive.
    /// Samples only discover witnesses; they never certify coverage.
    pub max_witness_probes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RegionFinishState {
    /// Only the material-coverage result, under the documented assumptions.
    Covered {
        residual_upper_mm: f64,
    },
    SpotLimit {
        xy: [f64; 2],
        residual_lower_mm: f64,
    },
    AuditIncomplete(super::stock_column::RefinedRegionCoverage),
}

#[derive(Debug, Clone)]
pub struct RegionFinishPlan {
    pub spots: Vec<Toolpath>,
    pub state: RegionFinishState,
    pub contact_queries: usize,
    pub sweep_queries: usize,
    pub examined_cells: usize,
}

/// Experimental whole-region residual planner. Each new second-tool spot is
/// based on a proven witness, cutter-compensated and checked for target gouge;
/// coverage is then checked again over the entire original region. Prior paths
/// must describe all real motion and use a different tool ID from the finishing
/// tool. Every audit and spot has bounded work. This is not export-ready:
/// tool changes, holder/fixtures, initial/final motion, machine, NC precision,
/// and actual execution order require separate checks.
#[allow(clippy::too_many_arguments)]
pub fn plan_region_residual_spots(
    auditor: &StockColumnAuditor,
    field: &super::contact::VCarveDepthField<'_>,
    patches: &[UpperPatch],
    prior_paths: &[Toolpath],
    prior_tools: &[Tool],
    finishing_tool: &Tool,
    plunge_rate: f64,
    process: ToolpathProcess,
    settings: RegionFinishSettings,
) -> Result<RegionFinishPlan> {
    use super::stock_column::{RefinedPatchCoverage, RefinedRegionCoverage, RefinementStop};
    ensure!(
        settings.max_spots <= 10_000
            && settings.max_moves > 0
            && settings.max_witness_probes <= 4096,
        "Invalid region finishing budget"
    );
    ensure!(
        settings.compensation.safe_z.is_finite()
            && settings.compensation.safe_z > auditor.stock_top() + 1e-8,
        "Finishing safe plane must be above stock"
    );
    ensure!(
        prior_tools.iter().all(|tool| tool.id != finishing_tool.id),
        "Finishing tool needs a distinct tool identity"
    );
    let mut tools = prior_tools.to_vec();
    tools.push(finishing_tool.clone());
    let mut paths = prior_paths.to_vec();
    let mut spots = Vec::new();
    let (mut contacts, mut sweeps, mut cells, mut points) = (0_usize, 0_usize, 0_usize, 0_usize);
    loop {
        let audit = auditor.certify_refined_vcarve_paths(
            field,
            patches,
            &paths,
            &tools,
            settings.stock,
            settings.coverage,
            settings.max_patches,
            settings.max_fan_triangles,
            settings.max_moves,
            settings.refinement,
        )?;
        let witness = match audit {
            RefinedRegionCoverage::Patches(RefinedPatchCoverage::Covered {
                residual_upper_mm,
                ..
            }) => {
                return Ok(RegionFinishPlan {
                    spots,
                    state: RegionFinishState::Covered { residual_upper_mm },
                    contact_queries: contacts,
                    sweep_queries: sweeps,
                    examined_cells: cells,
                });
            }
            RefinedRegionCoverage::Patches(RefinedPatchCoverage::NotProven {
                reason: RefinementStop::Residual,
                result:
                    Some(SolidPatchCoverage::Checked(CoverageCheck::Residual {
                        xy,
                        residual_lower_mm,
                        ..
                    })),
                ..
            }) => (xy, residual_lower_mm),
            other @ RefinedRegionCoverage::Patches(_) if settings.max_witness_probes > 0 => {
                let moves = super::motion_trace::trace_fixed_axis_paths(
                    &paths,
                    &tools,
                    auditor.stock_top(),
                    settings.max_moves,
                )?;
                if let Some(witness) =
                    find_region_residual_witness(auditor, field, &moves, settings)?
                {
                    witness
                } else {
                    return Ok(RegionFinishPlan {
                        spots,
                        state: RegionFinishState::AuditIncomplete(other),
                        contact_queries: contacts,
                        sweep_queries: sweeps,
                        examined_cells: cells,
                    });
                }
            }
            other => {
                return Ok(RegionFinishPlan {
                    spots,
                    state: RegionFinishState::AuditIncomplete(other),
                    contact_queries: contacts,
                    sweep_queries: sweeps,
                    examined_cells: cells,
                })
            }
        };
        if spots.len() >= settings.max_spots {
            return Ok(RegionFinishPlan {
                spots,
                state: RegionFinishState::SpotLimit {
                    xy: witness.0,
                    residual_lower_mm: witness.1,
                },
                contact_queries: contacts,
                sweep_queries: sweeps,
                examined_cells: cells,
            });
        }
        let mut remaining = settings.compensation;
        remaining.max_points = remaining
            .max_points
            .checked_sub(points)
            .ok_or_else(|| anyhow::anyhow!("Finishing point budget exceeded"))?;
        remaining.max_contact_queries = remaining
            .max_contact_queries
            .checked_sub(contacts)
            .ok_or_else(|| anyhow::anyhow!("Finishing contact budget exceeded"))?;
        remaining.max_sweep_queries = remaining
            .max_sweep_queries
            .checked_sub(sweeps)
            .ok_or_else(|| anyhow::anyhow!("Finishing sweep budget exceeded"))?;
        remaining.max_total_cells = remaining
            .max_total_cells
            .checked_sub(cells)
            .ok_or_else(|| anyhow::anyhow!("Finishing geometry budget exceeded"))?;
        let candidate = propose_residual_spot_candidate(
            auditor.surface(),
            field,
            finishing_tool,
            witness.0,
            plunge_rate,
            process,
            remaining,
        )?;
        points = points
            .checked_add(candidate.path.points.len())
            .ok_or_else(|| anyhow::anyhow!("Point count overflow"))?;
        contacts = contacts
            .checked_add(candidate.contact_queries)
            .ok_or_else(|| anyhow::anyhow!("Contact count overflow"))?;
        sweeps = sweeps
            .checked_add(candidate.sweep_queries)
            .ok_or_else(|| anyhow::anyhow!("Sweep count overflow"))?;
        cells = cells
            .checked_add(candidate.examined_cells)
            .ok_or_else(|| anyhow::anyhow!("Cell count overflow"))?;
        paths.push(candidate.path.clone());
        spots.push(candidate.path);
    }
}

/// Sample only to find a rejectable residual. Every accepted point is backed
/// by a full-sweep witness, an exact upper patch containing it, and a proven
/// solid column; absence of a sample is never used as a coverage proof.
fn find_region_residual_witness(
    auditor: &StockColumnAuditor,
    field: &super::contact::VCarveDepthField<'_>,
    moves: &[ResidualSweep],
    settings: RegionFinishSettings,
) -> Result<Option<([f64; 2], f64)>> {
    probe_region(
        auditor,
        field,
        moves,
        settings.stock,
        settings.max_witness_probes,
        settings.coverage.allowed_residual_mm,
        settings.coverage.max_witness_cells,
    )
}

/// Result for the enabled program prefix through the evaluated operation,
/// in model coordinates, before NC rounding. Does not assess overcut.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ProjectionResidual {
    Covered {
        residual_upper_mm: f64,
        threshold_mm: f64,
    },
    Witness {
        xy: [f64; 2],
        residual_lower_mm: f64,
        threshold_mm: f64,
    },
    NoWitness {
        threshold_mm: f64,
    },
    PreviousUnavailable,
    Unavailable,
}

/// Supply all previous and current paths in program order. A contact above
/// the design is a lower bound only if all potentially cutting moves are
/// included. A coverage proof must never count material removed by a G0.
pub fn check_projected_operation(
    model: &crate::WorkpieceModel,
    field: &super::contact::VCarveDepthField<'_>,
    paths: &[Toolpath],
    tools: &[Tool],
    threshold_mm: f64,
) -> Result<ProjectionResidual> {
    ensure!(
        threshold_mm.is_finite() && threshold_mm > 0.,
        "Invalid residual threshold"
    );
    let auditor = StockColumnAuditor::new(model)?;
    ensure!(
        paths.iter().all(|p| p.tapping.is_none()
            && p.laser.is_none()
            && matches!(
                p.operation,
                crate::OperationType::Contour
                    | crate::OperationType::Finishing
                    | crate::OperationType::Roughing
            )),
        "Residual analysis requires fixed-axis milling paths"
    );
    let moves =
        super::motion_trace::trace_fixed_axis_paths(paths, tools, auditor.stock_top(), 20_000)?;
    let stock = StockColumnSettings {
        max_triangles: 50_000,
        max_clip_vertices: 100_000,
    };
    // Bound the effort for long toolpaths. An unsuccessful search cannot
    // certify a clean floor, regardless of the number of probes.
    let probes = (500_000 / moves.len().max(1)).min(17 * 17);
    if let Some((xy, residual_lower_mm)) =
        probe_region(&auditor, field, &moves, stock, probes, threshold_mm, 25_000)?
    {
        return Ok(ProjectionResidual::Witness {
            xy,
            residual_lower_mm,
            threshold_mm,
        });
    }
    // Keep rapid moves in the rejection trace above, but never rely on
    // them to remove material. A residual reported by the coverage pass
    // must also hold against the complete trace before we display it.
    let mut cutting = Vec::new();
    let mut trace = moves.iter();
    for path in paths {
        for pair in path.points.windows(2) {
            if !pair[1].move_type.is_cutting()
                && pair.iter().all(|p| p.position.z > auditor.stock_top())
            {
                continue;
            }
            let movement = trace
                .next()
                .ok_or_else(|| anyhow::anyhow!("Missing trace move"))?;
            if pair[1].move_type.is_cutting() {
                cutting.push(*movement);
            }
        }
    }
    ensure!(trace.next().is_none(), "Unmatched residual trace");
    Ok(
        verify_footprint(&auditor, field, &cutting, &moves, stock, threshold_mm)?
            .unwrap_or(ProjectionResidual::NoWitness { threshold_mm }),
    )
}

fn verify_footprint(
    auditor: &StockColumnAuditor,
    field: &super::contact::VCarveDepthField<'_>,
    cutting: &[ResidualSweep],
    moves: &[ResidualSweep],
    stock: StockColumnSettings,
    threshold_mm: f64,
) -> Result<Option<ProjectionResidual>> {
    use super::{
        residual_witness::{
            prove_residual_at_point, ResidualWitnessCheck, ResidualWitnessSettings,
        },
        stock_column::{SolidPatchSetCoverage, SolidRegionCoverage},
        upper_patch::{certify_upper_patch, UpperPatchCheck},
    };
    let surface = auditor.surface();
    let (low, high) = field
        .region
        .bounds()
        .ok_or_else(|| anyhow::anyhow!("Empty outline"))?;
    let candidates = surface.triangles_in_box(low, high)?;
    let edges: usize = field.region.rings.iter().map(Vec::len).sum();
    if candidates.len() > 4096 || edges > 2048 || cutting.len() > 4096 || threshold_mm < 1e-5 {
        return Ok(None);
    }
    let mut patches = vec![];
    for triangle in candidates {
        crate::toolpath::cancellation::checkpoint()?;
        if (0..2).any(|axis| {
            triangle.vertices.iter().all(|p| p[axis] <= low[axis])
                || triangle.vertices.iter().all(|p| p[axis] >= high[axis])
        }) {
            continue;
        }
        if let UpperPatchCheck::Upper(patch) =
            certify_upper_patch(surface, triangle.triangle_index)?
        {
            patches.push(patch);
            if patches.len() > 512 {
                return Ok(None);
            }
        }
    }
    if patches.is_empty() || edges * patches.len() > 16_384 {
        return Ok(None);
    }
    let n = patches.len();
    let coverage = CoverageSettings {
        allowed_residual_mm: threshold_mm,
        max_cells: (16_000_000 / (n * (edges + cutting.len() + 1)))
            .min(180_000 / n)
            .max(1),
        max_pose_queries: 24_000_000 / n,
        max_witness_cells: 100_000 / n,
    };
    match auditor.certify_region_coverage(
        field.region,
        &patches,
        field,
        cutting,
        stock,
        coverage,
        512,
        2048,
    )? {
        SolidRegionCoverage::PatchSet(SolidPatchSetCoverage::Covered {
            residual_upper_mm, ..
        }) => Ok(Some(ProjectionResidual::Covered {
            residual_upper_mm,
            threshold_mm,
        })),
        SolidRegionCoverage::PatchSet(SolidPatchSetCoverage::NotCovered {
            result: SolidPatchCoverage::Checked(CoverageCheck::Residual { xy, .. }),
            ..
        }) => {
            let Some(hit) = surface.height(xy) else {
                return Ok(None);
            };
            let error = surface.coordinate_scale() * f64::EPSILON * 4096.;
            let target = hit.z + error - field.point_bounds(xy).0;
            if target >= hit.z - error {
                return Ok(None);
            }
            let check = prove_residual_at_point(
                xy,
                hit.z - error,
                target,
                moves,
                ResidualWitnessSettings {
                    allowed_residual_mm: threshold_mm,
                    max_cells: 25_000,
                },
            )?;
            Ok(match check {
                ResidualWitnessCheck::Proven {
                    residual_lower_mm, ..
                } => Some(ProjectionResidual::Witness {
                    xy,
                    residual_lower_mm,
                    threshold_mm,
                }),
                _ => None,
            })
        }
        _ => Ok(None),
    }
}

fn probe_region(
    auditor: &StockColumnAuditor,
    field: &super::contact::VCarveDepthField<'_>,
    moves: &[ResidualSweep],
    stock: StockColumnSettings,
    max_probes: usize,
    threshold_mm: f64,
    max_cells: usize,
) -> Result<Option<([f64; 2], f64)>> {
    use super::{
        residual_witness::{
            prove_residual_at_point, ResidualWitnessCheck, ResidualWitnessSettings,
        },
        upper_patch::{certify_upper_patch, inscribe_upper_patch, UpperPatchCheck},
    };
    let (low, high) = field
        .region
        .bounds()
        .ok_or_else(|| anyhow::anyhow!("Empty vector region"))?;
    let side = (max_probes as f64).sqrt().floor() as usize;
    if side == 0 {
        return Ok(None);
    }
    for row in 0..side {
        for col in 0..side {
            let xy = [
                low[0] + (high[0] - low[0]) * (col as f64 + 0.5) / side as f64,
                low[1] + (high[1] - low[1]) * (row as f64 + 0.5) / side as f64,
            ];
            if !field.region.contains(xy) {
                continue;
            }
            let Some(hit) = auditor.surface().height(xy) else {
                continue;
            };
            let (dlo, dhi) = field.point_bounds(xy);
            ensure!(
                dlo.is_finite() && dhi.is_finite() && dlo >= 0. && dhi >= dlo,
                "Invalid sampled depth bounds"
            );
            let scale = xy[0].abs().max(xy[1].abs()).max(hit.z.abs()).max(1.);
            let error = scale * f64::EPSILON * 2048.;
            let top = hit.z - error;
            let target = hit.z + error - dlo;
            if target > top || moves.len() > max_cells {
                continue;
            }
            let witness = prove_residual_at_point(
                xy,
                top,
                target,
                moves,
                ResidualWitnessSettings {
                    allowed_residual_mm: threshold_mm,
                    max_cells,
                },
            )?;
            let ResidualWitnessCheck::Proven {
                residual_lower_mm, ..
            } = witness
            else {
                continue;
            };
            let UpperPatchCheck::Upper(parent) =
                certify_upper_patch(auditor.surface(), hit.triangle_index)?
            else {
                continue;
            };
            let Some(local) = inscribe_upper_patch(auditor.surface(), &parent, xy, 50_000)? else {
                continue;
            };
            if matches!(
                auditor.certify(&local, field, stock)?,
                StockColumnCheck::Solid { .. }
            ) {
                return Ok(Some((xy, residual_lower_mm)));
            }
        }
    }
    Ok(None)
}

/// Repeatedly prove a residual on the patch, propose a checked axial pass with
/// the finishing tool, and audit the new material envelope. `prior_moves` must
/// include every physical cutting move before these spots, including other
/// tools. Links between spots are assumed to remain on the supplied safe plane
/// above the original stock. Tool changes, holders, fixtures, actual NC, and
/// earlier operations outside that supplied trace require separate validation.
#[allow(clippy::too_many_arguments)]
pub fn plan_residual_spots(
    auditor: &StockColumnAuditor,
    patch: &UpperPatch,
    field: &dyn DepthField,
    prior_moves: &[ResidualSweep],
    finishing_tool: &Tool,
    plunge_rate: f64,
    process: ToolpathProcess,
    settings: ResidualFinishSettings,
) -> Result<ResidualFinishPlan> {
    ensure!(
        settings.max_spots <= 10_000 && settings.max_total_moves >= prior_moves.len(),
        "Invalid residual-finishing work budget"
    );
    ensure!(
        settings.compensation.safe_z.is_finite()
            && settings.compensation.safe_z > auditor.stock_top() + 1e-8,
        "Residual-finishing safe plane must be above the imported stock"
    );
    let profile = BottomProfile::from_tool(finishing_tool)?;
    let mut moves = prior_moves.to_vec();
    let mut result = ResidualFinishPlan {
        spots: Vec::new(),
        state: ResidualFinishState::CoverageInconclusive {
            examined_cells: 0,
            pose_queries: 0,
            reason: CoverageLimit::NumericalResolution,
        },
        contact_queries: 0,
        sweep_queries: 0,
        examined_cells: 0,
    };
    let mut points = 0_usize;
    let mut previous_xy: Option<[f64; 2]> = None;
    if let Some(feed) = settings.bridge_feed {
        ensure!(
            feed.is_finite() && feed > 0.,
            "Invalid residual bridge feed"
        );
    }
    if let Some(tighter) = settings.planning_residual_mm {
        ensure!(
            tighter.is_finite()
                && tighter >= 1e-5
                && tighter < settings.coverage.allowed_residual_mm,
            "Planning residual must be positive and below the acceptance tolerance"
        );
    }
    loop {
        let checked =
            auditor.certify_coverage(patch, field, &moves, settings.stock, settings.coverage)?;
        // Once acceptance is already proven, never add unnecessary cuts.
        if let SolidPatchCoverage::Checked(CoverageCheck::Covered {
            residual_upper_mm, ..
        }) = checked
        {
            result.state = ResidualFinishState::PatchCovered { residual_upper_mm };
            return Ok(result);
        }
        if let SolidPatchCoverage::Stock(issue) = checked {
            result.state = ResidualFinishState::StockNotProven(issue);
            return Ok(result);
        }
        let (chosen, threshold) = if let Some(tighter) = settings.planning_residual_mm {
            let mut planning = settings.coverage;
            planning.allowed_residual_mm = tighter;
            let fine = auditor.certify_coverage(patch, field, &moves, settings.stock, planning)?;
            match fine {
                SolidPatchCoverage::Checked(CoverageCheck::Residual { .. }) => (fine, tighter),
                SolidPatchCoverage::Checked(CoverageCheck::Covered {
                    residual_upper_mm, ..
                }) => {
                    result.state = ResidualFinishState::PatchCovered { residual_upper_mm };
                    return Ok(result);
                }
                SolidPatchCoverage::Stock(issue) => {
                    result.state = ResidualFinishState::StockNotProven(issue);
                    return Ok(result);
                }
                SolidPatchCoverage::Checked(CoverageCheck::Inconclusive { .. }) => {
                    (checked, settings.coverage.allowed_residual_mm)
                }
            }
        } else {
            (checked, settings.coverage.allowed_residual_mm)
        };
        let xy = match chosen {
            SolidPatchCoverage::Stock(issue) => {
                result.state = ResidualFinishState::StockNotProven(issue);
                return Ok(result);
            }
            SolidPatchCoverage::Checked(CoverageCheck::Covered {
                residual_upper_mm, ..
            }) => {
                result.state = ResidualFinishState::PatchCovered { residual_upper_mm };
                return Ok(result);
            }
            SolidPatchCoverage::Checked(CoverageCheck::Inconclusive {
                examined_cells,
                pose_queries,
                reason,
            }) => {
                result.state = ResidualFinishState::CoverageInconclusive {
                    examined_cells,
                    pose_queries,
                    reason,
                };
                return Ok(result);
            }
            SolidPatchCoverage::Checked(CoverageCheck::Residual {
                xy,
                residual_lower_mm,
                ..
            }) => {
                if result.spots.len() >= settings.max_spots {
                    result.state = ResidualFinishState::SpotLimit {
                        xy,
                        residual_lower_mm,
                        threshold_mm: threshold,
                    };
                    return Ok(result);
                }
                xy
            }
        };
        let mut remaining = settings.compensation;
        remaining.max_points = remaining
            .max_points
            .checked_sub(points)
            .ok_or_else(|| anyhow::anyhow!("Finishing point budget exceeded"))?;
        remaining.max_contact_queries = remaining
            .max_contact_queries
            .checked_sub(result.contact_queries)
            .ok_or_else(|| anyhow::anyhow!("Finishing contact budget exceeded"))?;
        remaining.max_sweep_queries = remaining
            .max_sweep_queries
            .checked_sub(result.sweep_queries)
            .ok_or_else(|| anyhow::anyhow!("Finishing sweep budget exceeded"))?;
        remaining.max_total_cells = remaining
            .max_total_cells
            .checked_sub(result.examined_cells)
            .ok_or_else(|| anyhow::anyhow!("Finishing geometry budget exceeded"))?;
        let spot = if let (Some(from), Some(feed)) = (previous_xy, settings.bridge_feed) {
            propose_residual_bridge_candidate(
                auditor.surface(),
                field,
                finishing_tool,
                from,
                xy,
                plunge_rate,
                feed,
                process,
                remaining,
            )?
        } else {
            propose_residual_spot_candidate(
                auditor.surface(),
                field,
                finishing_tool,
                xy,
                plunge_rate,
                process,
                remaining,
            )?
        };
        previous_xy = Some(xy);
        let extra = spot.path.points.len().saturating_sub(1);
        ensure!(
            moves
                .len()
                .checked_add(extra)
                .is_some_and(|n| n <= settings.max_total_moves),
            "Residual-finishing move budget exceeded"
        );
        for edge in spot.path.points.windows(2) {
            moves.push(ResidualSweep {
                start: edge[0].position,
                end: edge[1].position,
                profile,
            });
        }
        points += spot.path.points.len();
        result.contact_queries += spot.contact_queries;
        result.sweep_queries += spot.sweep_queries;
        result.examined_cells += spot.examined_cells;
        result.spots.push(spot.path);
    }
}

/// Resume a budget-limited candidate plan without dropping its prior cuts.
/// `settings.max_spots` limits *additional* passes. Existing passes must be
/// unchanged, already checked candidates from the same stock and target; this
/// function rechecks their tool, process, axis, links and cutter sweeps against
/// the current target. Fixture, holder, tool-change and NC checks remain separate.
#[allow(clippy::too_many_arguments)]
pub fn resume_residual_spots(
    auditor: &StockColumnAuditor,
    patch: &UpperPatch,
    field: &dyn DepthField,
    prior_moves: &[ResidualSweep],
    previous: &ResidualFinishPlan,
    finishing_tool: &Tool,
    plunge_rate: f64,
    process: ToolpathProcess,
    settings: ResidualFinishSettings,
) -> Result<ResidualFinishPlan> {
    use crate::MoveType;
    use nalgebra::Vector3;
    let profile = BottomProfile::from_tool(finishing_tool)?;
    let mut moves = prior_moves.to_vec();
    let top = auditor.stock_top();
    let (mut rechecks, mut recheck_cells) = (0_usize, 0_usize);
    for path in &previous.spots {
        ensure!(
            path.tool_id == finishing_tool.id && path.process == Some(process),
            "Previous finishing tool or process differs"
        );
        ensure!(
            path.points.len() >= 2
                && path.points[0].move_type == MoveType::Rapid
                && path
                    .points
                    .last()
                    .is_some_and(|p| p.move_type == MoveType::Retract)
                && path.points[0].position.z > top
                && path.points.last().unwrap().position.z > top,
            "Previous finishing path lacks safe endpoints"
        );
        for p in &path.points {
            ensure!(
                p.position
                    .coords
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 1e8)
                    && p.orientation.as_ref() == &Vector3::z(),
                "Previous path requires finite fixed +Z poses"
            );
        }
        for edge in path.points.windows(2) {
            if matches!(edge[1].move_type, MoveType::Rapid | MoveType::Retract) {
                ensure!(
                    edge[0].position.xy() == edge[1].position.xy()
                        || (edge[0].position.z > top && edge[1].position.z > top),
                    "Previous rapid cannot be represented as a guaranteed linear cut"
                );
            }
            ensure!(
                rechecks < settings.compensation.max_sweep_queries,
                "Resume exceeds its sweep budget"
            );
            rechecks += 1;
            let checked = super::sweep_contact::check_cutter_sweep(
                auditor.surface(),
                field,
                profile,
                edge[0].position,
                edge[1].position,
                settings.compensation.sweep,
            )?;
            let cells = match checked {
                super::sweep_contact::CutterSweepCheck::Clear { examined_cells, .. } => {
                    examined_cells
                }
                super::sweep_contact::CutterSweepCheck::Gouge { .. } => {
                    anyhow::bail!("Previous finishing path gouges the current target")
                }
            };
            recheck_cells = recheck_cells
                .checked_add(cells)
                .ok_or_else(|| anyhow::anyhow!("Resume work count overflow"))?;
            ensure!(
                recheck_cells <= settings.compensation.max_total_cells,
                "Resume exceeds its geometry budget"
            );
            ensure!(
                moves.len() < settings.max_total_moves,
                "Resumed motion exceeds its budget"
            );
            moves.push(ResidualSweep {
                start: edge[0].position,
                end: edge[1].position,
                profile,
            });
        }
    }
    let mut remaining = settings;
    remaining.compensation.max_sweep_queries -= rechecks;
    remaining.compensation.max_total_cells -= recheck_cells;
    let mut next = plan_residual_spots(
        auditor,
        patch,
        field,
        &moves,
        finishing_tool,
        plunge_rate,
        process,
        remaining,
    )?;
    next.sweep_queries = next
        .sweep_queries
        .checked_add(rechecks)
        .ok_or_else(|| anyhow::anyhow!("Sweep count overflow"))?;
    next.examined_cells = next
        .examined_cells
        .checked_add(recheck_cells)
        .ok_or_else(|| anyhow::anyhow!("Cell count overflow"))?;
    next.contact_queries = next
        .contact_queries
        .checked_add(previous.contact_queries)
        .ok_or_else(|| anyhow::anyhow!("Contact count overflow"))?;
    next.sweep_queries = next
        .sweep_queries
        .checked_add(previous.sweep_queries)
        .ok_or_else(|| anyhow::anyhow!("Sweep count overflow"))?;
    next.examined_cells = next
        .examined_cells
        .checked_add(previous.examined_cells)
        .ok_or_else(|| anyhow::anyhow!("Cell count overflow"))?;
    let mut combined = previous.spots.clone();
    combined.extend(next.spots);
    next.spots = combined;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::StockShape,
        surface::{
            contact::ContactSettings,
            sweep_contact::SweepContactSettings,
            upper_patch::{certify_upper_patch, UpperPatchCheck},
        },
        Coolant,
    };
    struct Constant(f64);
    impl DepthField for Constant {
        fn depth(&self, _: [f64; 2]) -> f64 {
            self.0
        }
        fn bounds(&self, _: [f64; 2], _: [f64; 2]) -> (f64, f64) {
            (self.0, self.0)
        }
    }
    fn setup() -> (StockColumnAuditor, UpperPatch) {
        let mut model = crate::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../tests/fixtures/box_mm.stl"
        )))
        .unwrap();
        model.stock = StockShape::ImportedModel;
        let auditor = StockColumnAuditor::new(&model).unwrap();
        let patch = (0..auditor.surface().triangle_count())
            .find_map(|i| {
                let tri = auditor.surface().triangle(i).unwrap();
                if tri.vertices.iter().all(|v| v.z == 5.) {
                    if let UpperPatchCheck::Upper(patch) =
                        certify_upper_patch(auditor.surface(), i).unwrap()
                    {
                        return Some(patch);
                    }
                }
                None
            })
            .unwrap();
        (auditor, patch)
    }
    fn settings() -> ResidualFinishSettings {
        ResidualFinishSettings {
            stock: StockColumnSettings {
                max_triangles: 1000,
                max_clip_vertices: 100_000,
            },
            coverage: CoverageSettings {
                allowed_residual_mm: 0.1,
                max_cells: 1000,
                max_pose_queries: 100_000,
                max_witness_cells: 1000,
            },
            compensation: CompensationSettings {
                contact: ContactSettings {
                    tolerance_mm: 0.01,
                    max_cells: 200_000,
                    max_triangles: 1000,
                },
                sweep: SweepContactSettings {
                    allowed_gouge_mm: 0.02,
                    tolerance_mm: 0.002,
                    max_cells: 200_000,
                    max_triangles: 1000,
                },
                lift_margin_mm: 0.02,
                safe_z: 10.,
                max_split_depth: 16,
                max_points: 100,
                max_contact_queries: 100,
                max_sweep_queries: 100,
                max_total_cells: 1_000_000,
            },
            max_spots: 2,
            max_total_moves: 100,
            bridge_feed: None,
            planning_residual_mm: None,
        }
    }
    #[test]
    fn one_wide_spot_clears_a_full_flat_patch_and_keeps_the_second_tool_process() {
        let (auditor, patch) = setup();
        let tool = Tool::flat_end(8, "finish", 30., 5.);
        let process = ToolpathProcess {
            spindle_speed: 9000.,
            coolant: Coolant::Mist,
        };
        let plan = plan_residual_spots(
            &auditor,
            &patch,
            &Constant(1.),
            &[],
            &tool,
            120.,
            process,
            settings(),
        )
        .unwrap();
        assert!(
            matches!(plan.state,ResidualFinishState::PatchCovered { residual_upper_mm } if residual_upper_mm<=0.1)
        );
        assert_eq!(plan.spots.len(), 1);
        assert_eq!(plan.spots[0].tool_id, 8);
        assert_eq!(plan.spots[0].process, Some(process));
        assert_eq!(plan.spots[0].points[1].feed_rate, 120.);
    }
    #[test]
    fn optional_bridge_is_a_checked_cut_with_its_own_feed() {
        let (auditor, patch) = setup();
        let tool = Tool::flat_end(8, "finish", 2., 5.);
        let process = ToolpathProcess {
            spindle_speed: 9000.,
            coolant: Coolant::None,
        };
        let mut limits = settings();
        limits.bridge_feed = Some(300.);
        let plan = plan_residual_spots(
            &auditor,
            &patch,
            &Constant(1.),
            &[],
            &tool,
            120.,
            process,
            limits,
        )
        .unwrap();
        assert_eq!(plan.spots.len(), 2);
        assert!(plan.spots[1]
            .points
            .iter()
            .any(|p| p.move_type == crate::MoveType::Linear && p.feed_rate == 300.));
        assert!(matches!(plan.state, ResidualFinishState::SpotLimit { .. }));
    }
    #[test]
    fn resumes_limited_plan_without_losing_existing_passes() {
        let (auditor, patch) = setup();
        let tool = Tool::flat_end(8, "finish", 2., 5.);
        let process = ToolpathProcess {
            spindle_speed: 9000.,
            coolant: Coolant::None,
        };
        let mut limits = settings();
        limits.max_spots = 1;
        let first = plan_residual_spots(
            &auditor,
            &patch,
            &Constant(1.),
            &[],
            &tool,
            120.,
            process,
            limits,
        )
        .unwrap();
        assert_eq!(first.spots.len(), 1);
        assert!(matches!(first.state, ResidualFinishState::SpotLimit { .. }));
        let continued = resume_residual_spots(
            &auditor,
            &patch,
            &Constant(1.),
            &[],
            &first,
            &tool,
            120.,
            process,
            limits,
        )
        .unwrap();
        assert_eq!(continued.spots.len(), 2);
        assert_eq!(continued.spots[0].points.len(), first.spots[0].points.len());
        assert!(continued.contact_queries >= first.contact_queries);
        let mut changed = first.clone();
        changed.spots[0].tool_id = 99;
        assert!(resume_residual_spots(
            &auditor,
            &patch,
            &Constant(1.),
            &[],
            &changed,
            &tool,
            120.,
            process,
            limits
        )
        .is_err());
        let mut deep = first.clone();
        deep.spots[0].points[1].position.z = -5.;
        assert!(resume_residual_spots(
            &auditor,
            &patch,
            &Constant(1.),
            &[],
            &deep,
            &tool,
            120.,
            process,
            limits
        )
        .is_err());
        assert_eq!(first.spots.len(), 1);
    }
    #[test]
    fn spot_budget_and_invalid_stock_never_claim_completion() {
        let (auditor, patch) = setup();
        let tool = Tool::flat_end(8, "finish", 2., 5.);
        let process = ToolpathProcess {
            spindle_speed: 9000.,
            coolant: Coolant::None,
        };
        let mut limited = settings();
        limited.max_spots = 0;
        assert!(matches!(
            plan_residual_spots(
                &auditor,
                &patch,
                &Constant(1.),
                &[],
                &tool,
                120.,
                process,
                limited
            )
            .unwrap()
            .state,
            ResidualFinishState::SpotLimit { .. }
        ));
        assert!(matches!(
            plan_residual_spots(
                &auditor,
                &patch,
                &Constant(6.),
                &[],
                &tool,
                120.,
                process,
                settings()
            )
            .unwrap()
            .state,
            ResidualFinishState::StockNotProven(StockColumnCheck::BoundaryCrosses { .. })
        ));
        let mut invalid = settings();
        invalid.planning_residual_mm = Some(invalid.coverage.allowed_residual_mm);
        assert!(plan_residual_spots(
            &auditor,
            &patch,
            &Constant(1.),
            &[],
            &tool,
            120.,
            process,
            invalid
        )
        .is_err());
        let mut low = settings();
        low.compensation.safe_z = 4.;
        assert!(plan_residual_spots(
            &auditor,
            &patch,
            &Constant(1.),
            &[],
            &tool,
            120.,
            process,
            low
        )
        .is_err());
    }

    #[test]
    fn whole_region_plans_second_tool_spot_and_preserves_incomplete_state() {
        use super::super::{contact::VCarveDepthField, stock_column::PatchRefinementSettings};
        use crate::{geometry2d::Region2, OperationType, ToolShape, ToolpathPoint};
        use nalgebra::Point3;
        let (auditor, _) = setup();
        let patches: Vec<_> = (0..auditor.surface().triangle_count())
            .filter_map(|i| {
                let triangle = auditor.surface().triangle(i).unwrap();
                if triangle.vertices.iter().all(|p| p.z == 5.) {
                    if let UpperPatchCheck::Upper(patch) =
                        certify_upper_patch(auditor.surface(), i).unwrap()
                    {
                        return Some(patch);
                    }
                }
                None
            })
            .collect();
        assert_eq!(patches.len(), 2);
        let region = Region2::new(
            vec![vec![[0., 0.], [10., 0.], [10., 20.], [0., 20.]]],
            0.001,
        )
        .unwrap();
        let field = VCarveDepthField::new(&region, 90., Some(1.)).unwrap();
        let original = Tool::flat_end(1, "primary", 2., 5.);
        let mut path = Toolpath::new(1, OperationType::Contour, "above stock");
        path.points = vec![
            ToolpathPoint::rapid(Point3::new(0., 0., 10.)),
            ToolpathPoint::retract(Point3::new(0., 0., 10.)),
        ];
        let mut finish = Tool::flat_end(8, "V90 finish", 4., 5.);
        finish.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 4.,
            taper_angle: 90.,
            flute_length: 5.,
        };
        let process = ToolpathProcess {
            spindle_speed: 9000.,
            coolant: Coolant::Mist,
        };
        let base = settings();
        let limits = RegionFinishSettings {
            stock: base.stock,
            coverage: base.coverage,
            compensation: base.compensation,
            refinement: PatchRefinementSettings {
                max_checks: 100,
                max_depth: 8,
            },
            max_patches: 4,
            max_fan_triangles: 10,
            max_moves: 100,
            max_spots: 1,
            max_witness_probes: 64,
        };
        let (xy, residual) = find_region_residual_witness(&auditor, &field, &[], limits)
            .unwrap()
            .expect("uncut stock must yield a certified witness");
        assert!(field.region.contains(xy) && residual > 0.1);
        assert!(find_region_residual_witness(
            &auditor,
            &field,
            &[],
            RegionFinishSettings {
                max_witness_probes: 0,
                ..limits
            }
        )
        .unwrap()
        .is_none());
        let wide = Tool::flat_end(9, "clearing", 60., 5.);
        let tip = Point3::new(5., 10., 4.);
        let clearing = [ResidualSweep {
            start: tip,
            end: tip,
            profile: BottomProfile::from_tool(&wide).unwrap(),
        }];
        assert!(
            find_region_residual_witness(&auditor, &field, &clearing, limits)
                .unwrap()
                .is_none()
        );
        let plan = plan_region_residual_spots(
            &auditor,
            &field,
            &patches,
            &[path.clone()],
            &[original.clone()],
            &finish,
            120.,
            process,
            limits,
        )
        .unwrap();
        assert_eq!(plan.spots.len(), 1);
        assert_eq!(plan.spots[0].tool_id, finish.id);
        assert_eq!(plan.spots[0].process, Some(process));
        assert!(matches!(
            plan.state,
            RegionFinishState::SpotLimit { .. } | RegionFinishState::AuditIncomplete(_)
        ));
        let zero = RegionFinishSettings {
            max_spots: 0,
            ..limits
        };
        let limited = plan_region_residual_spots(
            &auditor,
            &field,
            &patches,
            &[path.clone()],
            &[original.clone()],
            &finish,
            120.,
            process,
            zero,
        )
        .unwrap();
        assert!(limited.spots.is_empty());
        assert!(
            matches!(limited.state, RegionFinishState::SpotLimit { residual_lower_mm, .. } if residual_lower_mm > 0.1)
        );
        assert!(plan_region_residual_spots(
            &auditor,
            &field,
            &patches,
            &[path],
            &[finish.clone()],
            &finish,
            120.,
            process,
            limits
        )
        .is_err());
    }
}
