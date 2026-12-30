//! Migration: what the payload decided, before doing any of it.

use crownui::kit::{ButtonVariant, Segment, icons, segmented_bar};
use crownui::prelude::{Color, Cx, Signal, Styled, View, WHITE, hstack, vstack};

use crate::engine::btrfs;
use crate::engine::plan::{Plan, bytes};
use crate::ui::Wizard;
use crate::ui::components::{summary_tile, surface};
use crate::ui::layout::{BLOCK_GAP, PageParts, caption, muted, tiles, wizard_pill};
use crate::ui::palette::{RAIL, TROUGH};

const BAR_HEIGHT: f32 = 12.0;
const LEGEND_GAP: f32 = 18.0;
const DOT: f32 = 8.0;
const KEPT: Color = RAIL;
const CROWNOS: Color = WHITE;
const FREE: Color = TROUGH;

pub fn build(cx: &mut Cx, wizard: Signal<Wizard>) -> PageParts {
    let Some(plan) = wizard.with_untracked(cx, |wizard| wizard.plan().cloned()) else {
        return super::blocked::build(cx, wizard);
    };
    PageParts::new(
        "CrownOS is ready to install",
        "The Migration Assistant set aside this space.",
    )
    .content(vstack((allocation(&plan), facts(&plan))).gap(BLOCK_GAP))
    .leading(crate::ui::layout::edit_partitions_pill(wizard))
    .actions(wizard_pill(
        wizard,
        "Continue",
        ButtonVariant::Primary,
        Wizard::advance,
    ))
}

/// The disk as one bar: what the existing system keeps, what CrownOS takes, what is left.
fn allocation(plan: &Plan) -> impl View + use<> {
    let crownos = plan.crownos_bytes();
    let kept = plan.windows_bytes;
    let free = plan.disk_size_bytes.saturating_sub(crownos + kept);
    let legend = hstack((
        (kept > 0).then(|| legend_item(KEPT, format!("Kept — {}", bytes(kept)))),
        legend_item(CROWNOS, format!("CrownOS — {}", bytes(crownos))),
        legend_item(FREE, format!("Free — {}", bytes(free))),
    ))
    .gap(LEGEND_GAP)
    .items_center();
    surface((
        caption(format!("{} — {}", plan.disk, bytes(plan.disk_size_bytes))),
        segmented_bar([
            Segment::new(kept as f32, KEPT),
            Segment::new(crownos as f32, CROWNOS),
            Segment::new(free as f32, FREE),
        ])
        .h(BAR_HEIGHT),
        legend,
    ))
}

fn legend_item(color: Color, label: String) -> impl View {
    hstack((
        vstack(()).size(DOT).rounded(DOT / 2.0).bg(color),
        muted(label),
    ))
    .gap(6.0)
    .items_center()
}

/// The handful of facts worth checking. The whole description is the step
/// list on the confirmation page; repeating it here would be a second
/// description that can drift from the one that runs.
fn facts(plan: &Plan) -> impl View + use<> {
    let filesystem = btrfs::FILESYSTEM_NAME;
    let swap = match (&plan.swap_partition, plan.swap_file_bytes) {
        (Some(partition), _) => format!("{} swap partition", bytes(partition.size_bytes())),
        (None, Some(size)) => format!("{} swap file", bytes(size)),
        (None, None) => "no swap".to_owned(),
    };
    let untouched = plan.windows.as_ref().map_or_else(
        || "Nothing else is on this disk".to_owned(),
        |windows| format!("{} is left untouched", windows.path),
    );
    tiles((
        summary_tile(
            icons::HARD_DRIVE,
            "CrownOS partition",
            format!("{} · {}", plan.root.path, bytes(plan.root.size_bytes())),
        ),
        summary_tile(
            icons::LAYERS,
            "Filesystem",
            format!("{filesystem} · {swap}"),
        ),
        summary_tile(
            icons::SHIELD_CHECK,
            if plan.boot_partition.is_some() {
                "New EFI partition"
            } else {
                "Shared EFI partition"
            },
            plan.esp.path.clone(),
        ),
        summary_tile(icons::LAPTOP, "Existing system", untouched),
    ))
}
