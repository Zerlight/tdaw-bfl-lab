"""Reviewable CSV, Markdown, and SVG outputs for final-matrix analysis."""

from __future__ import annotations

import csv
import html
from pathlib import Path
from typing import Any

from scripts.final_matrix_spec import MatrixSpec

COLORS = ("#64748b", "#2563eb", "#d97706", "#059669")
SYSTEM_COST_METRICS = {
    "mean_model_training_ms": "Summed client-training call walls (ms)",
    "mean_server_validation_ms": "Summed server-validation call walls (ms)",
    "mean_round_wall_ms": "Round wall (ms)",
    "mean_bridge_total_wall_ms": "Python/Rust bridge total wall (ms)",
    "mean_rust_algorithm_phase_sum_ms": "Rust algorithm phase sum (ms)",
    "mean_baseline_total_wall_ms": "FedAvg baseline total wall (ms)",
}


def _write_csv(path: Path, rows: list[dict[str, Any]]) -> None:
    if not rows:
        raise ValueError(f"cannot write an empty table to {path}")
    with path.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def _write_markdown(
    path: Path,
    spec: MatrixSpec,
    condition_rows: list[dict[str, Any]],
    provenance: dict[str, Any],
) -> None:
    lookup = {
        (str(row["condition_id"]), str(row["metric"])): row for row in condition_rows
    }
    metrics = list(spec.primary_metrics)
    missing = [
        f"{condition.condition_id}/{metric}"
        for condition in spec.conditions
        for metric in metrics
        if (condition.condition_id, metric) not in lookup
    ]
    if missing:
        raise ValueError("primary metric statistics are missing: " + ", ".join(missing))
    warning = provenance.get("reproducibility_warning")
    lines = [
        "# Frozen temporal-ablation analysis",
        "",
        f"Research question: {spec.research_question}",
        "",
        f"Verified runs: {provenance['successful_run_count']} completed, 0 failed.",
        f"Git commit: `{provenance['git_commit']}`; worktree dirty: `{str(provenance['git_dirty']).lower()}`.",
        "Experiment-source scope clean: "
        f"`{str(provenance['experiment_source_clean']).lower()}`; scoped tree: "
        f"`{provenance['experiment_source_tree_sha256']}`.",
    ]
    if warning:
        lines.extend(["", f"> **Reproducibility warning:** {warning}"])
    lines.extend(
        [
            "",
            "Each cell is `mean ± sample SD [two-sided 95% Student-t CI]` across three "
            "seeds. The CI uses 2 degrees of freedom (`t* = 4.30265273`), not a normal "
            "approximation, and may be wide.",
            "FedAvg has no trust state; its plotted attacker-trust value is the runtime's "
            "diagnostic placeholder `1.0`, not a defense measurement.",
            "",
            "| Condition | "
            + " | ".join(metric.replace("_", " ") for metric in metrics)
            + " |",
            "|---|" + "---:|" * len(metrics),
        ]
    )
    for condition in spec.conditions:
        cells = []
        for metric in metrics:
            row = lookup[(condition.condition_id, metric)]
            cells.append(
                f"{row['mean']:.4f} ± {row['sample_sd']:.4f} "
                f"[{row['ci95_low']:.4f}, {row['ci95_high']:.4f}]"
            )
        lines.append(f"| {condition.label} | " + " | ".join(cells) + " |")
    cost_rows = [
        lookup[(condition.condition_id, metric)]
        for condition in spec.conditions
        for metric in SYSTEM_COST_METRICS
        if (condition.condition_id, metric) in lookup
    ]
    if cost_rows:
        lines.extend(
            [
                "",
                "## System cost",
                "",
                "Wall totals overlap their child phases and must not be added together. "
                "Method-specific rows are omitted when inapplicable.",
                "",
                "| Condition | Metric | Mean | Sample SD | 95% Student-t CI |",
                "|---|---|---:|---:|---:|",
            ]
        )
        for row in cost_rows:
            lines.append(
                f"| {row['condition_label']} | {SYSTEM_COST_METRICS[str(row['metric'])]} "
                f"| {row['mean']:.4f} | {row['sample_sd']:.4f} | "
                f"[{row['ci95_low']:.4f}, {row['ci95_high']:.4f}] |"
            )
    lines.extend(
        [
            "",
            "Generated artifacts: `run-metrics.csv`, `condition-summary.csv`, "
            "`round-summary.csv`, `final-metrics.svg`, and `round-trajectories.svg`.",
            "",
        ]
    )
    path.write_text("\n".join(lines), encoding="utf-8")


def _bounds(rows: list[dict[str, Any]]) -> tuple[float, float]:
    low = min(float(row["ci95_low"]) for row in rows)
    high = max(float(row["ci95_high"]) for row in rows)
    padding = max((high - low) * 0.1, abs(low) * 0.01, 0.01)
    return low - padding, high + padding


def _y(value: float, top: float, height: float, low: float, high: float) -> float:
    return top + height * (1 - (value - low) / (high - low))


def _axes(
    parts: list[str],
    *,
    left: float,
    top: float,
    width: float,
    height: float,
    low: float,
    high: float,
    title: str,
) -> None:
    parts.append(
        f'<text x="{left + width / 2:.1f}" y="{top - 18:.1f}" text-anchor="middle" '
        f'font-size="17" font-weight="600">{html.escape(title)}</text>'
    )
    for index in range(5):
        fraction = index / 4
        py = top + height * (1 - fraction)
        value = low + fraction * (high - low)
        parts.append(
            f'<line x1="{left:.1f}" y1="{py:.1f}" x2="{left + width:.1f}" '
            f'y2="{py:.1f}" stroke="#e2e8f0"/>'
        )
        parts.append(
            f'<text x="{left - 8:.1f}" y="{py + 4:.1f}" text-anchor="end" '
            f'font-size="11" fill="#475569">{value:.3f}</text>'
        )
    parts.append(
        f'<path d="M {left:.1f} {top:.1f} V {top + height:.1f} H {left + width:.1f}" '
        'fill="none" stroke="#334155"/>'
    )


def _svg(parts: list[str], width: int, height: int) -> str:
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}">\n'
        '<rect width="100%" height="100%" fill="white"/>\n'
        '<g font-family="ui-sans-serif, system-ui, sans-serif" fill="#0f172a">\n'
        + "\n".join(parts)
        + "\n</g>\n</svg>\n"
    )


def _write_condition_plot(
    path: Path, spec: MatrixSpec, statistics_rows: list[dict[str, Any]]
) -> None:
    panels = (
        ("final_accuracy", "Final test accuracy"),
        ("mean_active_malicious_weight_mass", "Malicious weight mass (active rounds)"),
    )
    parts: list[str] = []
    for panel_index, (metric, title) in enumerate(panels):
        rows = [row for row in statistics_rows if row["metric"] == metric]
        low, high = _bounds(rows)
        left, top, panel_width, panel_height = 85 + panel_index * 550, 85, 450, 335
        _axes(
            parts,
            left=left,
            top=top,
            width=panel_width,
            height=panel_height,
            low=low,
            high=high,
            title=title,
        )
        by_id = {row["condition_id"]: row for row in rows}
        for index, condition in enumerate(spec.conditions):
            row = by_id[condition.condition_id]
            x = left + panel_width * (index + 1) / (len(spec.conditions) + 1)
            mean_y = _y(row["mean"], top, panel_height, low, high)
            low_y = _y(row["ci95_low"], top, panel_height, low, high)
            high_y = _y(row["ci95_high"], top, panel_height, low, high)
            color = COLORS[index]
            parts.extend(
                [
                    f'<path d="M {x:.1f} {high_y:.1f} V {low_y:.1f} M {x - 6:.1f} '
                    f"{high_y:.1f} H {x + 6:.1f} M {x - 6:.1f} {low_y:.1f} H "
                    f'{x + 6:.1f}" stroke="{color}" stroke-width="2"/>',
                    f'<circle cx="{x:.1f}" cy="{mean_y:.1f}" r="5" fill="{color}"/>',
                    f'<text x="{x:.1f}" y="{top + panel_height + 23:.1f}" '
                    f'text-anchor="middle" font-size="11">{html.escape(condition.label)}</text>',
                ]
            )
    parts.append(
        '<text x="560" y="488" text-anchor="middle" font-size="11" fill="#475569">'
        "Points are means; whiskers are 95% Student-t confidence intervals (n = 3)."
        "</text>"
    )
    path.write_text(_svg(parts, 1120, 520), encoding="utf-8")


def _write_trajectory_plot(
    path: Path, spec: MatrixSpec, statistics_rows: list[dict[str, Any]]
) -> None:
    panels = (
        ("test_accuracy", "Test accuracy"),
        ("attacker_trust", "Attacker trust (FedAvg = 1.0 placeholder)"),
    )
    parts: list[str] = []
    for panel_index, (metric, title) in enumerate(panels):
        rows = [row for row in statistics_rows if row["metric"] == metric]
        low, high = _bounds(rows)
        left, top, panel_width, panel_height = 85 + panel_index * 550, 85, 450, 335
        rounds = sorted({int(row["round"]) for row in rows})

        def x_for(round_number: int) -> float:
            return left + panel_width * (round_number - rounds[0]) / (
                rounds[-1] - rounds[0]
            )

        step = panel_width / (len(rounds) - 1)
        activity = {int(row["round"]): bool(row["attack_active"]) for row in rows}
        for round_number in rounds:
            if activity[round_number]:
                x = x_for(round_number)
                parts.append(
                    f'<rect x="{max(left, x - step / 2):.1f}" y="{top:.1f}" '
                    f'width="{min(left + panel_width, x + step / 2) - max(left, x - step / 2):.1f}" '
                    f'height="{panel_height:.1f}" fill="#fee2e2" opacity="0.6"/>'
                )
        _axes(
            parts,
            left=left,
            top=top,
            width=panel_width,
            height=panel_height,
            low=low,
            high=high,
            title=title,
        )
        for index, condition in enumerate(spec.conditions):
            selected = sorted(
                (row for row in rows if row["condition_id"] == condition.condition_id),
                key=lambda row: int(row["round"]),
            )
            upper = [
                (
                    x_for(int(row["round"])),
                    _y(row["ci95_high"], top, panel_height, low, high),
                )
                for row in selected
            ]
            lower = [
                (
                    x_for(int(row["round"])),
                    _y(row["ci95_low"], top, panel_height, low, high),
                )
                for row in reversed(selected)
            ]
            band = " ".join(f"{x:.1f},{y:.1f}" for x, y in [*upper, *lower])
            line = " ".join(
                f"{x_for(int(row['round'])):.1f},{_y(row['mean'], top, panel_height, low, high):.1f}"
                for row in selected
            )
            color = COLORS[index]
            parts.append(f'<polygon points="{band}" fill="{color}" opacity="0.10"/>')
            parts.append(
                f'<polyline points="{line}" fill="none" stroke="{color}" stroke-width="2"/>'
            )
        for round_number in (rounds[0], 5, 10, 15, rounds[-1]):
            parts.append(
                f'<text x="{x_for(round_number):.1f}" y="{top + panel_height + 20:.1f}" '
                f'text-anchor="middle" font-size="11">{round_number}</text>'
            )
    for index, condition in enumerate(spec.conditions):
        x = 300 + index * 200
        parts.append(
            f'<line x1="{x}" y1="500" x2="{x + 24}" y2="500" '
            f'stroke="{COLORS[index]}" stroke-width="3"/>'
        )
        parts.append(
            f'<text x="{x + 31}" y="504" font-size="11">{html.escape(condition.label)}</text>'
        )
    parts.append(
        '<text x="1040" y="504" text-anchor="end" font-size="11" fill="#991b1b">'
        "red bands = active attack</text>"
    )
    path.write_text(_svg(parts, 1120, 540), encoding="utf-8")


def write_analysis_outputs(
    output_dir: Path,
    spec: MatrixSpec,
    run_rows: list[dict[str, Any]],
    condition_rows: list[dict[str, Any]],
    round_rows: list[dict[str, Any]],
    provenance: dict[str, Any],
) -> None:
    output_dir.mkdir(parents=True, exist_ok=True)
    _write_csv(output_dir / "run-metrics.csv", run_rows)
    _write_csv(output_dir / "condition-summary.csv", condition_rows)
    _write_csv(output_dir / "round-summary.csv", round_rows)
    _write_markdown(output_dir / "tables.md", spec, condition_rows, provenance)
    _write_condition_plot(output_dir / "final-metrics.svg", spec, condition_rows)
    _write_trajectory_plot(output_dir / "round-trajectories.svg", spec, round_rows)
