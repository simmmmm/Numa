use super::*;

pub(super) fn build_effects(
    state: &App,
    all: &[(&'static str, &gtk::Scale, Readout); SLIDER_COUNT],
    global_only: &dyn Fn(&gtk::Widget),
    mask_only: &dyn Fn(&gtk::Widget),
) -> gtk::Box {
    let effects = page_column();

    let presence_header = section_header("Presence");
    effects.append(&presence_header);

    for (name, scale, readout) in all[11..13].iter().chain(&all[22..23]) {
        let row = slider_row(state, name, scale, *readout);
        effects.append(&row);
    }

    for (title, range, frame_only) in [("Mist", 39..40, true), ("Vignette", 23..27, true), ("Grain", 27..30, false)] {
        let header = section_header(title);
        if frame_only {
            global_only(header.as_ref());
        }
        effects.append(&header);
        for (name, scale, readout) in &all[range] {
            let row = slider_row(state, name, scale, *readout);
            if frame_only {
                global_only(row.as_ref());
            }
            effects.append(&row);
        }
    }

    let header = section_header("Unrecognisable");
    mask_only(header.as_ref());
    effects.append(&header);
    let scale = &state.panel.mask_unrecognisable;
    let row = slider_row(state, "Pixelate \u{2194} Blur", scale, Readout::Signed(0));
    row.set_tooltip_text(Some("Large blocks to the left, a blur to the right. The detail is gone from the export."));
    mask_only(row.as_ref());
    effects.append(&row);

    effects
}
