//! End-to-end geometric error budget across CAD import, f32 mesh storage,
//! 2D curve flattening, surface contact, sweep checks, and NC quantization (Etap E7 / D03).

use crate::Units;
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};

/// Conservative half-ULP coordinate quantization error in millimetres for an
/// NC dialect emitting `decimals` digits after the decimal point.
pub fn nc_quantization_error_mm(units: Units, decimals: u32) -> Result<f64> {
    ensure!(
        decimals <= 9,
        "NC decimal precision ({decimals}) must be at most 9 digits"
    );
    let unit_mm = match units {
        Units::Metric => 1.0,
        Units::Imperial => 25.4,
    };
    Ok(0.5 * 10_f64.powi(-(decimals as i32)) * unit_mm)
}

/// Conservative 3D Euclidean rounding error introduced by storing f64 vertex
/// coordinates in `parry3d::shape::TriMesh` (`f32`).
pub fn mesh_f32_error_mm(max_abs_coord_mm: f64) -> Result<f64> {
    ensure!(
        max_abs_coord_mm.is_finite() && max_abs_coord_mm >= 0.0,
        "Coordinate scale must be finite and non-negative"
    );
    Ok(max_abs_coord_mm.max(1.0) * (f32::EPSILON as f64) * 0.5 * 3_f64.sqrt())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorComponent {
    StepChordDeflection,
    MeshF32Rounding,
    CurveFlattening,
    ContactSolver,
    SweepGouge,
    NcQuantization,
}

impl ErrorComponent {
    pub fn label(self) -> &'static str {
        match self {
            ErrorComponent::StepChordDeflection => "STEP tessellation chord deflection",
            ErrorComponent::MeshF32Rounding => "f32 mesh vertex rounding",
            ErrorComponent::CurveFlattening => "2D curve flattening tolerance",
            ErrorComponent::ContactSolver => "surface contact solver tolerance",
            ErrorComponent::SweepGouge => "sweep gouge allowance & solver tolerance",
            ErrorComponent::NcQuantization => "NC coordinate quantization",
        }
    }
}

/// Explicit conservative error sum across every approximation in a CAM pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ErrorBudget {
    pub target_tolerance_mm: f64,
    pub step_chord_error_mm: f64,
    pub mesh_f32_rounding_mm: f64,
    pub curve_flattening_mm: f64,
    pub contact_solver_mm: f64,
    pub sweep_gouge_mm: f64,
    pub nc_quantization_mm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ErrorBudgetReport {
    pub target_tolerance_mm: f64,
    pub total_error_mm: f64,
    pub within_budget: bool,
    pub excess_mm: f64,
    pub dominant: ErrorComponent,
    pub recommended_step_deflection_mm: Option<f64>,
}

impl ErrorBudget {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.target_tolerance_mm.is_finite() && self.target_tolerance_mm > 0.0,
            "Target tolerance must be finite and positive"
        );
        for (name, v) in [
            ("step_chord_error_mm", self.step_chord_error_mm),
            ("mesh_f32_rounding_mm", self.mesh_f32_rounding_mm),
            ("curve_flattening_mm", self.curve_flattening_mm),
            ("contact_solver_mm", self.contact_solver_mm),
            ("sweep_gouge_mm", self.sweep_gouge_mm),
            ("nc_quantization_mm", self.nc_quantization_mm),
        ] {
            ensure!(
                v.is_finite() && v >= 0.0,
                "Error budget component {name} must be finite and non-negative"
            );
        }
        Ok(())
    }

    pub fn evaluate(&self) -> Result<ErrorBudgetReport> {
        self.validate()?;
        let components = [
            (ErrorComponent::StepChordDeflection, self.step_chord_error_mm),
            (ErrorComponent::MeshF32Rounding, self.mesh_f32_rounding_mm),
            (ErrorComponent::CurveFlattening, self.curve_flattening_mm),
            (ErrorComponent::ContactSolver, self.contact_solver_mm),
            (ErrorComponent::SweepGouge, self.sweep_gouge_mm),
            (ErrorComponent::NcQuantization, self.nc_quantization_mm),
        ];
        let total_error_mm: f64 = components.iter().map(|(_, v)| *v).sum();
        let dominant = components
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(c, _)| c)
            .unwrap_or(ErrorComponent::StepChordDeflection);

        let non_step = total_error_mm - self.step_chord_error_mm;
        let recommended_step_deflection_mm = if self.target_tolerance_mm > non_step {
            Some((self.target_tolerance_mm - non_step) * 0.5)
        } else {
            None
        };
        let within_budget = total_error_mm <= self.target_tolerance_mm;
        let excess_mm = (total_error_mm - self.target_tolerance_mm).max(0.0);

        Ok(ErrorBudgetReport {
            target_tolerance_mm: self.target_tolerance_mm,
            total_error_mm,
            within_budget,
            excess_mm,
            dominant,
            recommended_step_deflection_mm,
        })
    }

    /// Enforce that total conservative error does not exceed `target_tolerance_mm`.
    /// Never claims compliance by silently omitting upstream tessellation or NC error.
    pub fn enforce(&self) -> Result<ErrorBudgetReport> {
        let report = self.evaluate()?;
        if !report.within_budget {
            let hint = match report.recommended_step_deflection_mm {
                Some(rec) if report.dominant == ErrorComponent::StepChordDeflection => {
                    format!(
                        "; reduce STEP linear deflection to <= {rec:.4} mm or widen target tolerance"
                    )
                }
                _ => "; tighten solver/curve tolerances or widen target tolerance".into(),
            };
            bail!(
                "Total geometric error ({:.6} mm) exceeds target budget ({:.6} mm) by {:.6} mm; dominant contributor: {}{}",
                report.total_error_mm,
                report.target_tolerance_mm,
                report.excess_mm,
                report.dominant.label(),
                hint
            );
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_step_deflection_cannot_claim_0_01_mm_budget() {
        let budget = ErrorBudget {
            target_tolerance_mm: 0.01,
            step_chord_error_mm: 0.05,
            mesh_f32_rounding_mm: mesh_f32_error_mm(100.0).unwrap(),
            curve_flattening_mm: 0.002,
            contact_solver_mm: 0.001,
            sweep_gouge_mm: 0.002,
            nc_quantization_mm: nc_quantization_error_mm(Units::Metric, 3).unwrap(),
        };
        let report = budget.evaluate().unwrap();
        assert!(!report.within_budget);
        assert_eq!(report.dominant, ErrorComponent::StepChordDeflection);
        assert!(report.total_error_mm > 0.05);
        let err = budget.enforce().unwrap_err().to_string();
        assert!(err.contains("STEP tessellation"), "{err}");
    }

    #[test]
    fn tight_step_and_metric_nc_fit_within_0_01_mm_budget() {
        let budget = ErrorBudget {
            target_tolerance_mm: 0.01,
            step_chord_error_mm: 0.002,
            mesh_f32_rounding_mm: mesh_f32_error_mm(100.0).unwrap(),
            curve_flattening_mm: 0.001,
            contact_solver_mm: 0.001,
            sweep_gouge_mm: 0.002,
            nc_quantization_mm: nc_quantization_error_mm(Units::Metric, 3).unwrap(),
        };
        let report = budget.enforce().unwrap();
        assert!(report.within_budget);
        assert_eq!(report.excess_mm, 0.0);
        assert!(report.total_error_mm < 0.01);
    }

    #[test]
    fn imperial_nc_and_large_coordinates_account_for_quantization_and_f32_loss() {
        let mm_3dec = nc_quantization_error_mm(Units::Metric, 3).unwrap();
        let in_4dec = nc_quantization_error_mm(Units::Imperial, 4).unwrap();
        assert!((mm_3dec - 0.0005).abs() < 1e-12);
        assert!((in_4dec - 0.00127).abs() < 1e-12);
        assert!(nc_quantization_error_mm(Units::Metric, 12).is_err());

        let small = mesh_f32_error_mm(50.0).unwrap();
        let large = mesh_f32_error_mm(50_000.0).unwrap();
        assert!(large > small * 500.0);
    }
}
