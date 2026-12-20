use super::*;

pub(super) struct ExportJob {
    pub(super) source: Source,
    pub(super) document: Document,

    pub(super) to: Option<PathBuf>,
}

static HDR_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn turn_hdr_on(state: &App, on: bool) {
    state.catalog.remember(numa::io::pages::EXPERIMENT_HDR_EXPORT, &on);
    HDR_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(super) fn recall_hdr(state: &App) {
    let on = state.catalog.recall::<bool>(numa::io::pages::EXPERIMENT_HDR_EXPORT).unwrap_or(false);
    HDR_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(super) fn hdr_on() -> bool {
    HDR_ON.load(std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn open_job(state: &App) -> Option<ExportJob> {
    state.open.borrow().as_ref().map(|photo| ExportJob {
        source: photo.source.clone(),
        document: photo.document.clone(),
        to: None,
    })
}

pub(super) fn export_current(state: &App, parent: &impl IsA<gtk::Widget>) {
    let Some(job) = open_job(state) else { return };
    export_dialog(state, parent, vec![job]);
}

pub(super) fn export_now(state: &App) {
    let Some(job) = open_job(state) else { return };
    let Some(directory) = export_directory(state) else { return };
    let settings = state.export.settings.borrow().clone();
    exporting::run_export(state, vec![job], settings, directory);
}

pub(super) fn export_directory(state: &App) -> Option<PathBuf> {
    if let Some(folder) = state.export.settings.borrow().folder.clone() {
        return Some(folder);
    }
    match state.libraries.current.borrow().clone() {
        Some(library) => Some(library.export_dir()),
        None => {
            state.toast("No folder selected — pick one to export into");
            None
        }
    }
}

pub(super) fn export_buttons(state: &App, act: fn(&App)) -> (gtk::Box, gtk::Button) {
    let group = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    group.add_css_class("linked");

    let export = primary_button("Export");
    export.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| act(&state)
    ));
    export.add_css_class("export-primary");
    group.append(&export);

    let more = gtk::Button::from_icon_name("pan-down-symbolic");
    primary(&more);
    more.add_css_class("export-primary");
    more.set_tooltip_text(Some("Export settings…"));
    more.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |button| {

            if state.stack.visible_child_name().as_deref() == Some("editor") {
                export_current(&state, button);
            } else {
                export_selection(&state, button);
            }
        }
    ));
    group.append(&more);

    (group, export)
}

pub(super) fn refresh_export_button(state: &App) {
    let summary = state.export.settings.borrow().summary();
    for button in [&state.export.button, &state.export.library_export] {
        if let Some(button) = button.borrow().clone() {
            button.set_tooltip_text(Some(&format!("Export — {summary}. The arrow asks for something else")));
        }
    }
}

pub(super) fn export_selected_now(state: &App) {
    let jobs = selected_jobs(state);
    if jobs.is_empty() {
        state.toast("Select photos to export");
        return;
    }
    let Some(directory) = export_directory(state) else { return };
    let settings = state.export.settings.borrow().clone();
    exporting::run_export(state, jobs, settings, directory);
}

pub(super) fn export_selection(state: &App, parent: &impl IsA<gtk::Widget>) {
    if refused_offline(state, selected_ids(state), "exporting") {
        return;
    }
    let jobs = selected_jobs(state);
    if jobs.is_empty() {
        state.toast("Select photos to export");
        return;
    }
    export_dialog(state, parent, jobs);
}

pub(super) fn selected_jobs(state: &App) -> Vec<ExportJob> {
    let selected = selected_ids(state);
    let cards = state.grid.cards.borrow();
    photo_jobs(state, selected.into_iter().filter_map(|id| cards.get(&id).map(|photo| (id, photo.path.clone()))))
}

pub(super) fn photo_jobs(state: &App, photos: impl IntoIterator<Item = (i64, PathBuf)>) -> Vec<ExportJob> {
    photos
        .into_iter()
        .map(|(id, path)| {
            let document = state
                .catalog
                .load_edits(id)
                .ok()
                .flatten()
                .unwrap_or_else(|| Document::new(path.to_string_lossy().to_string()));
            ExportJob { source: Source::Photo { id, path }, document, to: None }
        })
        .collect()
}

pub(super) fn export_dialog(state: &App, parent: &impl IsA<gtk::Widget>, jobs: Vec<ExportJob>) {
    export_dialog_for(state, parent, jobs, None);
}

pub(super) fn export_dialog_for(
    state: &App,
    parent: &impl IsA<gtk::Widget>,
    jobs: Vec<ExportJob>,
    album: Option<export_album::Group>,
) {
    let library = state.libraries.current.borrow().clone();

    let fallback = || {
        library
            .as_ref()
            .map(|library| library.export_dir())
            .or_else(|| glib::user_special_dir(glib::UserDirectory::Pictures))
    };
    let settings = state.export.settings.borrow().clone();
    let Some(folder) = settings.folder.clone().or_else(fallback).filter(|_| library.is_some() || album.is_some())
    else {
        state.toast("No folder selected — pick one to export into");
        return;
    };
    let destination = Rc::new(RefCell::new(folder));
    let opened_size = settings.size;
    let controls = Controls::new(state, &destination);

    if let ([job], None, Some(photo)) = (jobs.as_slice(), &album, state.open.borrow().as_ref()) {
        if matches!((&job.source, &photo.source), (Source::Photo { id: a, .. }, Source::Photo { id: b, .. }) if a == b)
        {
            controls.print_rows.kept.set(Some(export::kept_size(&job.document, photo.full_size.0, photo.full_size.1)));
        }
    }
    controls.write(&settings);

    let home = home::Destination::new(state);

    let count = album.as_ref().map_or(jobs.len(), |album| album.count);
    let jobs_holder = Rc::new(RefCell::new(jobs));

    let dialog = adw::Dialog::new();

    dialog.set_title(&match (&album, count) {
        (Some(album), _) => format!("Export {}", album.name),
        (None, 1) => "Export this photograph".to_string(),
        (None, many) => format!("Export {} photographs", places::grouped(many as i64)),
    });
    dialog.set_content_width(480);
    dialog.set_content_height(720);
    let export = primary_button(&album.as_ref().map_or("Export".to_string(), export_album::Group::button));
    let header = dialog_header(&dialog, &export);
    let clamp = adw::Clamp::new();
    clamp.set_child(Some(&controls.page));
    clamp.set_margin_top(12);
    clamp.set_margin_bottom(24);
    clamp.set_margin_start(12);
    clamp.set_margin_end(12);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroller.set_child(Some(&clamp));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&scroller));
    dialog.set_child(Some(&view));
    dialog.set_default_widget(Some(&export));
    match &album {

        Some(album) => {
            controls.page.prepend(&album.group);
            controls.template.set_visible(false);
            controls.size.set_visible(false);
            album.follow(&controls.size);
        }
        None => {
            controls.page.prepend(&home.group);
            home.connect_changed(glib::clone!(
                #[strong]
                controls,
                #[strong(rename_to = group)]
                home.group,
                #[weak]
                export,
                move |how| controls.show_home(how, &group, &export)
            ));
        }
    }

    controls.print_rows.crop_to.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        controls,
        #[weak]
        dialog,
        move |_| {
            let fit = controls.print_rows.kept.get().map(|kept| numa::io::print::fit(kept, controls.print()));
            if let Some((long, short)) = fit.and_then(|fit| fit.ratio) {
                dialog.close();
                crop::crop_to(&state, (long, short));
            }
        }
    ));

    export.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        jobs_holder,
        #[weak]
        dialog,
        move |_| {
            let chosen = controls.read();

            let kept = match &album {
                Some(_) => export::ExportSettings { size: opened_size, ..chosen.clone() },
                None => chosen.clone(),
            };
            *state.export.settings.borrow_mut() = kept.clone();
            state.catalog.remember(EXPORT_SETTINGS, &kept);
            refresh_export_button(&state);

            let jobs = std::mem::take(&mut *jobs_holder.borrow_mut());
            let directory = destination.borrow().clone();
            dialog.close();
            if let Some(album) = &album {
                return album.run(&state, export::ExportSettings { size: album.size(), ..chosen }, directory);
            }
            home.remember(&state);
            if let Some(how) = home.chosen() {
                return home::send(&state, jobs, how, chosen);
            }
            exporting::run_export(&state, jobs, chosen, directory);
        }
    ));

    dialog.present(Some(parent));
}

fn formats() -> Vec<(export::Format, &'static str)> {
    use export::Format::*;
    let mut formats = vec![(Jpeg, "JPEG"), (Png, "PNG"), (Tiff, "TIFF 16-bit"), (Avif, "AVIF")];
    if numa::io::jxl::is_available() {
        formats.push((Jxl, "JPEG XL"));
    }
    formats.push((Dng, "DNG"));
    formats
}

pub(super) const EXPORT_PRESETS: &str = "export-presets";

#[derive(Clone)]
struct Controls {
    page: gtk::Box,
    formats: Vec<export::Format>,
    format: adw::ComboRow,
    space: adw::ComboRow,
    quality: adw::SpinRow,
    size: adw::ComboRow,
    sharpen: adw::SwitchRow,

    sharpen_wish: Rc<Cell<bool>>,
    hdr: adw::SwitchRow,
    metadata: adw::SwitchRow,
    strip_location: adw::SwitchRow,
    strip_serials: adw::SwitchRow,
    no_ai_training: adw::SwitchRow,
    keywords: adw::SwitchRow,
    creator: adw::EntryRow,
    copyright: adw::EntryRow,
    watermark: adw::ExpanderRow,
    watermark_text: adw::EntryRow,
    corner: adw::ComboRow,
    watermark_size: adw::SpinRow,
    template: adw::EntryRow,
    destination: Rc<RefCell<PathBuf>>,
    folder: adw::ActionRow,

    proof: adw::ComboRow,
    profiles: Vec<numa::io::print::Profile>,
    choice: Rc<RefCell<(Option<String>, bool)>>,
    print_rows: PrintRows,
}

#[derive(Clone)]
struct PrintRows {
    papers: Vec<numa::io::print::PaperSize>,
    print_size: adw::ComboRow,
    crop_to: gtk::Button,
    long_side: adw::SpinRow,
    unit: adw::ComboRow,
    ppi: adw::ComboRow,

    paper: adw::ComboRow,
    strength: adw::ComboRow,

    kept: Rc<Cell<Option<(u32, u32)>>>,
}

const PRINT: usize = EDGES.len() + 1;

impl Controls {
    fn new(state: &App, destination: &Rc<RefCell<PathBuf>>) -> Self {
        let formats = formats();
        let names: Vec<&str> = formats.iter().map(|(_, name)| *name).collect();
        let format = combo("Format", &names);

        let space = combo("Colour space", &ColourSpace::ALL.iter().map(|space| space.name()).collect::<Vec<_>>());
        let quality = adw::SpinRow::with_range(1.0, 100.0, 1.0);
        quality.set_title("Quality");
        let mut sizes = vec!["Full size".to_string()];
        sizes.extend(EDGES.iter().map(|edge| format!("{edge} px on the long edge")));
        sizes.push("For Print".to_string());

        if numa::io::upscale::is_installed() {
            sizes.push("Twice the size (Super Resolution)".to_string());
        }
        let size = combo("Size", &sizes.iter().map(String::as_str).collect::<Vec<_>>());

        let sharpen = switch("Sharpen after resizing", "");
        let (proof, profiles) = proof_row();
        let papers = numa::io::print::papers(numa::io::print::inches_first(&locale()));
        let mut names: Vec<&str> = papers.iter().map(|paper| paper.name).collect();
        names.push("Custom Size");
        let print_size = combo("Print Size", &names);
        let crop_to = gtk::Button::new();
        crop_to.set_valign(gtk::Align::Center);
        crop_to.set_tooltip_text(Some("Open Crop with the paper's shape"));
        print_size.add_suffix(&crop_to);
        let long_side = adw::SpinRow::with_range(1.0, 300.0, 0.5);
        long_side.set_title("Long Side");
        long_side.set_digits(1);
        let unit = combo("Unit", &["Centimetres", "Inches"]);
        let ppi = combo(
            "Resolution",
            &numa::io::print::PPIS.map(|ppi| format!("{ppi} ppi")).iter().map(String::as_str).collect::<Vec<_>>(),
        );
        let paper = combo("Output Sharpening", &numa::io::print::Paper::ALL.map(numa::io::print::Paper::name));
        paper.set_subtitle("For the paper, on the file only: the screen never shows it");
        let strength = combo("Strength", &numa::io::print::Strength::ALL.map(numa::io::print::Strength::name));
        let hdr = switch("HDR", "Brighter highlights on screens that can show them");

        let metadata = switch("Keep the camera's data", "Camera, lens, exposure, date");
        let strip_location = switch("Remove location", "Leave the camera's GPS position out");
        let strip_serials = switch("Remove camera serials", "Leave the body's and the lens's serial numbers out");
        let no_ai_training = switch("Prohibit AI training", "Say in the file that it may not be used to train AI");
        let keywords = switch(
            "Stars, caption and keywords",
            "The rating, colour label, caption, title and keywords, and the people and albums it is in",
        );
        let creator = entry("Creator");
        let copyright = entry("Copyright");
        let details = adw::ExpanderRow::new();
        details.set_title("Metadata");
        for row in [
            metadata.upcast_ref::<gtk::Widget>(),
            strip_location.upcast_ref(),
            strip_serials.upcast_ref(),
            keywords.upcast_ref(),
            creator.upcast_ref(),
            copyright.upcast_ref(),
            no_ai_training.upcast_ref(),
        ] {
            details.add_row(row);
        }

        let watermark = adw::ExpanderRow::new();
        watermark.set_title("Watermark");
        watermark.set_show_enable_switch(true);
        let watermark_text = entry("Text");
        let corner = combo("Position", &export::Corner::ALL.map(export::Corner::name));
        let watermark_size = adw::SpinRow::with_range(5.0, 80.0, 1.0);
        watermark_size.set_title("Size");
        watermark_size.set_subtitle("Thousandths of the long edge");
        for row in [watermark_text.upcast_ref::<gtk::Widget>(), corner.upcast_ref(), watermark_size.upcast_ref()] {
            watermark.add_row(row);
        }

        let template = entry("File name");
        template.set_tooltip_text(Some("{stem} is the original's name, {index} a number that keeps it new"));

        let presets = adw::PreferencesGroup::new();
        let file = adw::PreferencesGroup::new();
        for row in [
            format.upcast_ref::<gtk::Widget>(),
            space.upcast_ref(),
            proof.upcast_ref(),
            quality.upcast_ref(),
            size.upcast_ref(),
            print_size.upcast_ref(),
            long_side.upcast_ref(),
            unit.upcast_ref(),
            ppi.upcast_ref(),
            paper.upcast_ref(),
            strength.upcast_ref(),
            sharpen.upcast_ref(),
            hdr.upcast_ref(),
        ] {
            file.add(row);
        }
        let extra = adw::PreferencesGroup::new();
        extra.add(&details);
        extra.add(&watermark);
        let place = adw::PreferencesGroup::new();
        let folder = folder_row(destination);
        place.add(&template);
        place.add(&folder);

        let page = gtk::Box::new(gtk::Orientation::Vertical, 18);
        for group in [&presets, &file, &extra, &place] {
            page.append(group);
        }
        let controls = Self {
            page,
            formats: formats.iter().map(|(format, _)| *format).collect(),
            format,
            space,
            quality,
            size,
            sharpen,
            sharpen_wish: Rc::new(Cell::new(false)),
            hdr,
            metadata,
            strip_location,
            strip_serials,
            no_ai_training,
            keywords,
            creator,
            copyright,
            watermark,
            watermark_text,
            corner,
            watermark_size,
            template,
            destination: destination.clone(),
            folder,
            proof,
            profiles,
            choice: state.editor_page.proof.choice.clone(),
            print_rows: PrintRows {
                papers,
                print_size,
                crop_to,
                long_side,
                unit,
                ppi,
                paper,
                strength,
                kept: Rc::new(Cell::new(None)),
            },
        };
        presets.add(&preset_row(state, &controls));
        controls.connect_sensitivity();
        controls
    }

    fn read(&self) -> export::ExportSettings {
        let format = self.formats.get(self.format.selected() as usize).copied().unwrap_or(export::Format::Jpeg);
        export::ExportSettings {
            template: match self.template.text().trim() {
                "" => export::ExportSettings::default().template,
                text => text.to_string(),
            },
            format,
            quality: self.quality.value() as u8,
            size: match self.size.selected() as usize {
                0 => export::Size::Full,
                at if at <= EDGES.len() => export::Size::LongEdge(EDGES[at - 1]),
                PRINT => export::Size::Print(self.print()),
                _ => export::Size::Double,
            },
            sharpen: self.sharpen_wish.get(),
            metadata: self.metadata.is_active(),
            folder: Some(self.destination.borrow().clone()),
            space: ColourSpace::ALL.get(self.space.selected() as usize).copied().unwrap_or_default(),
            hdr: self.hdr.is_active() && hdr_on(),
            creator: self.creator.text().to_string(),
            copyright: self.copyright.text().to_string(),
            keywords: self.keywords.is_active(),
            strip_location: self.strip_location.is_active(),
            strip_serials: self.strip_serials.is_active(),
            no_ai_training: self.no_ai_training.is_active(),
            watermark: export::Watermark {
                on: self.watermark.enables_expansion(),
                text: self.watermark_text.text().to_string(),
                corner: export::Corner::ALL
                    .get(self.corner.selected() as usize)
                    .copied()
                    .unwrap_or(export::Corner::BottomRight),
                size: self.watermark_size.value() as u16,
            },
            proof: (self.proof.selected() as usize).checked_sub(1).and_then(|at| self.profiles.get(at)).map(
                |profile| numa::io::print::Target { file: profile.file.clone(), perceptual: self.choice.borrow().1 },
            ),
        }
    }

    fn write(&self, settings: &export::ExportSettings) {
        self.format.set_selected(self.formats.iter().position(|format| *format == settings.format).unwrap_or(0) as u32);
        self.space.set_selected(ColourSpace::ALL.iter().position(|one| *one == settings.space).unwrap_or(0) as u32);
        self.quality.set_value(settings.quality as f64);
        self.size.set_selected(match settings.size {
            export::Size::Full => 0,
            export::Size::LongEdge(edge) => EDGES.iter().position(|e| *e == edge).map_or(0, |at| at as u32 + 1),

            export::Size::Double => (numa::io::upscale::is_installed() as u32) * (PRINT as u32 + 1),
            export::Size::Print(_) => PRINT as u32,
        });
        let print = settings.size.print().unwrap_or(numa::io::print::PrintSize::of(self.print_rows.papers[0], 300));
        let named = print.paper_size().and_then(|paper| self.print_rows.papers.iter().position(|one| *one == paper));
        self.print_rows.print_size.set_selected(named.unwrap_or(self.print_rows.papers.len()) as u32);
        self.print_rows.unit.set_selected(print.inches as u32);
        self.print_rows.long_side.set_value(print.long as f64 / if print.inches { 2540.0 } else { 1000.0 });
        self.print_rows
            .ppi
            .set_selected(numa::io::print::PPIS.iter().position(|ppi| *ppi == print.ppi).unwrap_or(1) as u32);
        self.print_rows
            .paper
            .set_selected(numa::io::print::Paper::ALL.iter().position(|one| *one == print.paper).unwrap_or(0) as u32);
        self.print_rows.strength.set_selected(
            numa::io::print::Strength::ALL.iter().position(|one| *one == print.strength).unwrap_or(1) as u32,
        );
        self.sharpen_wish.set(settings.sharpen);
        self.hdr.set_active(settings.hdr);
        self.metadata.set_active(settings.metadata);
        self.strip_location.set_active(settings.strip_location);
        self.strip_serials.set_active(settings.strip_serials);
        self.no_ai_training.set_active(settings.no_ai_training);
        self.keywords.set_active(settings.keywords);
        self.creator.set_text(&settings.creator);
        self.copyright.set_text(&settings.copyright);
        self.watermark.set_enable_expansion(settings.watermark.on);
        self.watermark_text.set_text(&settings.watermark.text);
        self.corner.set_selected(
            export::Corner::ALL.iter().position(|one| *one == settings.watermark.corner).unwrap_or(0) as u32,
        );
        self.watermark_size.set_value(settings.watermark.size as f64);
        self.template.set_text(&settings.template);
        let proofed = settings
            .proof
            .as_ref()
            .and_then(|target| self.profiles.iter().position(|profile| profile.file == target.file));
        self.proof.set_selected(proofed.map_or(0, |at| at as u32 + 1));
        self.refresh();
    }

    fn print(&self) -> numa::io::print::PrintSize {
        use numa::io::print::{Paper, PrintSize, Strength, PPIS};
        let ppi = PPIS.get(self.print_rows.ppi.selected() as usize).copied().unwrap_or(300);
        let mut print = match self.print_rows.papers.get(self.print_rows.print_size.selected() as usize) {
            Some(paper) => PrintSize::of(*paper, ppi),
            None => {
                let inches = self.print_rows.unit.selected() == 1;
                let long = (self.print_rows.long_side.value() * if inches { 2540.0 } else { 1000.0 }).round() as u32;
                PrintSize { long: long.max(1), short: 0, ppi, inches, paper: Paper::None, strength: Strength::Standard }
            }
        };
        print.paper = Paper::ALL.get(self.print_rows.paper.selected() as usize).copied().unwrap_or_default();
        print.strength = Strength::ALL.get(self.print_rows.strength.selected() as usize).copied().unwrap_or_default();
        print
    }

    fn refresh_print(&self, dng: bool) {
        let printing = !dng && self.size.selected() as usize == PRINT;
        let custom = self.print_rows.print_size.selected() as usize == self.print_rows.papers.len();
        for row in [
            self.print_rows.print_size.upcast_ref::<gtk::Widget>(),
            self.print_rows.ppi.upcast_ref(),
            self.print_rows.paper.upcast_ref(),
            self.print_rows.strength.upcast_ref(),
        ] {
            row.set_visible(printing);
        }
        self.print_rows.long_side.set_visible(printing && custom);
        self.print_rows.unit.set_visible(printing && custom);
        self.sharpen.set_visible(!printing);
        if !printing {
            return;
        }
        let print = self.print();
        let sharpens = print.paper != numa::io::print::Paper::None;
        self.print_rows.strength.set_sensitive(sharpens);
        self.print_rows.strength.set_subtitle(if sharpens { "" } else { "Choose a paper to sharpen for" });
        let fit = self.print_rows.kept.get().map(|kept| numa::io::print::fit(kept, print));
        self.print_rows.ppi.set_subtitle(&match &fit {
            Some(fit) => fit.short_of.clone().unwrap_or_else(|| {
                format!("{} × {} px", places::grouped(fit.pixels.0 as i64), places::grouped(fit.pixels.1 as i64))
            }),
            None => format!("{} px on the long side", places::grouped(print.pixels() as i64)),
        });
        let shape = fit.as_ref().and_then(|fit| fit.shape.clone().zip(fit.ratio_name.clone()));
        self.print_rows.print_size.set_subtitle(shape.as_ref().map_or("", |(shape, _)| shape.as_str()));
        self.print_rows.crop_to.set_visible(shape.is_some());
        if let Some((_, ratio)) = shape {
            self.print_rows.crop_to.set_label(&format!("Crop to {ratio}"));
        }
    }

    fn refresh(&self) {
        let format = self.formats.get(self.format.selected() as usize).copied().unwrap_or(export::Format::Jpeg);
        let dng = format == export::Format::Dng;
        self.quality.set_sensitive(format.is_lossy());
        self.quality.set_subtitle(match format {
            export::Format::Jxl => "100 is lossless",
            _ => "92 is where a copy stops being distinguishable",
        });

        let labs = matches!(format, export::Format::Jpeg | export::Format::Png | export::Format::Tiff);
        let proofed = labs && self.proof.selected() > 0;
        self.proof.set_sensitive(labs);
        self.proof.set_subtitle(&match (proofed, self.profiles.is_empty()) {
            (true, _) => format!(
                "Converted to it, {}, and tagged with it — for a lab that asks for its own profile",
                if self.choice.borrow().1 { "perceptual" } else { "relative colorimetric" }
            ),
            (false, true) => "A lab's own profile: add one in the editor, under Proof for Print".to_string(),
            (false, false) => "Most labs take sRGB".to_string(),
        });
        self.hdr.set_sensitive(format == export::Format::Jpeg && !proofed);
        self.hdr.set_visible(hdr_on());
        self.metadata.set_sensitive(format.carries_metadata());
        for row in [self.space.upcast_ref::<gtk::Widget>(), self.size.upcast_ref(), self.watermark.upcast_ref()] {
            row.set_sensitive(!dng);
        }
        self.space.set_sensitive(!dng && !proofed);
        let reduced = (1..=EDGES.len() as u32).contains(&self.size.selected());

        let sharpens = !dng && reduced;
        self.sharpen.set_sensitive(sharpens);
        self.sharpen.set_active(sharpens && self.sharpen_wish.get());

        self.sharpen.set_subtitle(match (dng, reduced) {
            (true, _) => "Not for a DNG, which is the raw data",
            (false, true) => "Puts back the edge the reduction took off",
            (false, false) => "Only when Size is smaller than the original",
        });
        self.refresh_print(dng);
        self.size.set_subtitle(match self.size.selected() as usize > PRINT {
            true => "Minutes a photograph, on the graphics card or off it",
            false => "",
        });
        let chosen = ColourSpace::ALL.get(self.space.selected() as usize).copied().unwrap_or_default();
        self.space.set_subtitle(&match (format, chosen) {
            (export::Format::Dng, _) => "The raw data, with a preview in sRGB".to_string(),
            _ if proofed => "The profile below decides".to_string(),
            (export::Format::Avif, ColourSpace::AdobeRgb | ColourSpace::ProPhoto) => {
                "Written as Display P3: AVIF has no code for this one".to_string()
            }
            _ => chosen.note().to_string(),
        });
    }

    fn show_home(&self, how: Option<home::How>, home: &adw::PreferencesGroup, export: &gtk::Button) {
        self.folder.set_visible(how.is_none());
        self.format.set_sensitive(how.is_none());
        let mut group = self.page.first_child();
        while let Some(widget) = group {
            if widget != *home.upcast_ref::<gtk::Widget>() {
                widget.set_sensitive(how != Some(home::How::Originals));
            }
            group = widget.next_sibling();
        }
        export.set_label(if how.is_some() { home::SEND_HOME } else { "Export" });
    }

    fn connect_sensitivity(&self) {
        self.print_rows.long_side.connect_value_notify(glib::clone!(
            #[strong(rename_to = controls)]
            self,
            move |_| controls.refresh()
        ));
        let wish = self.sharpen_wish.clone();
        self.sharpen.connect_active_notify(move |row| {
            if row.is_sensitive() {
                wish.set(row.is_active());
            }
        });
        for row in [
            &self.format,
            &self.space,
            &self.size,
            &self.proof,
            &self.print_rows.print_size,
            &self.print_rows.unit,
            &self.print_rows.ppi,
            &self.print_rows.paper,
        ] {
            row.connect_selected_notify(glib::clone!(
                #[strong(rename_to = controls)]
                self,
                move |_| controls.refresh()
            ));
        }
    }
}

fn locale() -> String {
    ["LC_ALL", "LC_MEASUREMENT", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .unwrap_or_default()
}

pub(super) fn proof_row() -> (adw::ComboRow, Vec<numa::io::print::Profile>) {
    let profiles: Vec<_> = numa::io::print::profiles().into_iter().filter(|profile| profile.rgb).collect();
    let names: Vec<&str> =
        std::iter::once("None").chain(profiles.iter().map(|profile| profile.name.as_str())).collect();
    (combo("Proof With", &names), profiles)
}

fn combo(title: &str, names: &[&str]) -> adw::ComboRow {
    let row = adw::ComboRow::new();
    row.set_title(title);
    row.set_model(Some(&gtk::StringList::new(names)));
    row
}

fn switch(title: &str, subtitle: &str) -> adw::SwitchRow {
    let row = adw::SwitchRow::new();
    row.set_title(title);
    row.set_subtitle(subtitle);
    row
}

fn entry(title: &str) -> adw::EntryRow {
    let row = adw::EntryRow::new();
    row.set_title(title);
    row
}

pub(super) fn proof_settings(last: &export::ExportSettings) -> export::ExportSettings {
    let name = [&last.watermark.text, &last.creator, &last.copyright]
        .into_iter()
        .find(|text| !text.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| "Proof".to_string());
    export::ExportSettings {
        format: export::Format::Jpeg,
        quality: 70,
        size: export::Size::LongEdge(2048),
        sharpen: true,
        metadata: true,
        strip_location: true,
        strip_serials: true,
        no_ai_training: true,
        hdr: false,
        space: numa::core::space::ColourSpace::default(),
        watermark: export::Watermark { on: true, text: name, ..last.watermark.clone() },
        ..last.clone()
    }
}

fn preset_row(state: &App, controls: &Controls) -> adw::ComboRow {
    let presets = Rc::new(RefCell::new(
        state.catalog.recall::<Vec<(String, export::ExportSettings)>>(EXPORT_PRESETS).unwrap_or_default(),
    ));
    let row = adw::ComboRow::new();
    row.set_title("Preset");
    let fill = glib::clone!(
        #[weak]
        row,
        #[strong]
        presets,
        move || {
            let mut names = vec!["As last time".to_string(), "Proof".to_string()];
            names.extend(presets.borrow().iter().map(|(name, _)| name.clone()));
            row.set_model(Some(&gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>())));
        }
    );
    fill();
    let last = state.export.settings.borrow().clone();
    row.connect_selected_notify(glib::clone!(
        #[strong]
        controls,
        #[strong]
        presets,
        move |row| match row.selected() {
            0 => controls.write(&last),
            1 => controls.write(&proof_settings(&last)),
            at => {
                if let Some((_, settings)) = presets.borrow().get(at as usize - 2) {
                    controls.write(settings);
                }
            }
        }
    ));

    let save = gtk::Button::from_icon_name("document-save-symbolic");
    save.set_tooltip_text(Some("Save these settings as a preset"));
    let forget = gtk::Button::from_icon_name("user-trash-symbolic");
    forget.set_tooltip_text(Some("Forget this preset"));
    for button in [&save, &forget] {
        button.add_css_class("flat");
        button.set_valign(gtk::Align::Center);
        row.add_suffix(button);
    }
    save.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        controls,
        #[strong]
        presets,
        #[strong]
        fill,
        #[weak]
        row,
        move |button| {
            let name_row = entry("Name");
            let ask = adw::AlertDialog::new(Some("Save Export Preset"), None);
            let group = adw::PreferencesGroup::new();
            group.add(&name_row);
            ask.set_extra_child(Some(&group));
            ask.add_response("cancel", "Cancel");
            ask.add_response("save", "Save");
            ask.set_default_response(Some("save"));
            ask.connect_response(
                Some("save"),
                glib::clone!(
                    #[strong]
                    state,
                    #[strong]
                    controls,
                    #[strong]
                    presets,
                    #[strong]
                    fill,
                    #[weak]
                    row,
                    move |_, _| {
                        let name = name_row.text().trim().to_string();
                        if name.is_empty() {
                            return;
                        }
                        let settings = export::ExportSettings { folder: None, ..controls.read() };
                        let mut list = presets.borrow_mut();
                        list.retain(|(have, _)| *have != name);
                        list.push((name.clone(), settings));
                        list.sort_by_key(|(name, _)| name.to_lowercase());
                        state.catalog.remember(EXPORT_PRESETS, &*list);
                        let at = list.iter().position(|(have, _)| *have == name).unwrap_or(0);
                        drop(list);
                        fill();
                        row.set_selected(at as u32 + 2);
                    }
                ),
            );
            ask.present(Some(button));
        }
    ));
    forget.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        presets,
        #[weak]
        row,
        move |_| {
            let at = row.selected() as usize;
            if at < 2 {
                return;
            }
            presets.borrow_mut().remove(at - 2);
            state.catalog.remember(EXPORT_PRESETS, &*presets.borrow());
            fill();
            row.set_selected(0);
        }
    ));
    row
}

pub(super) const EDGES: [u32; 5] = [4096, 2560, 2048, 1600, 1080];

pub(super) fn folder_row(destination: &Rc<RefCell<PathBuf>>) -> adw::ActionRow {
    let folder = adw::ActionRow::new();
    folder.set_title("Folder");
    set_row_subtitle(&folder, &destination.borrow().display().to_string());
    folder.set_subtitle_lines(2);
    let choose = gtk::Button::from_icon_name("folder-open-symbolic");
    choose.set_valign(gtk::Align::Center);
    choose.add_css_class("flat");
    choose.set_tooltip_text(Some("Choose another folder"));
    choose.connect_clicked(glib::clone!(
        #[weak]
        folder,
        #[strong]
        destination,
        move |button| {
            let dialog = gtk::FileDialog::new();
            dialog.set_title("Export Into");
            dialog.set_initial_folder(Some(&gtk::gio::File::for_path(destination.borrow().as_path())));
            let window = button.root().and_downcast::<gtk::Window>();
            dialog.select_folder(
                window.as_ref(),
                gtk::gio::Cancellable::NONE,
                glib::clone!(
                    #[weak]
                    folder,
                    #[strong]
                    destination,
                    move |chosen| {

                        let Some(path) = chosen.ok().and_then(|file| file.path()) else { return };
                        set_row_subtitle(&folder, &path.display().to_string());
                        *destination.borrow_mut() = path;
                    }
                ),
            );
        }
    ));
    folder.add_suffix(&choose);
    folder.set_activatable_widget(Some(&choose));
    folder
}

#[derive(Clone)]
pub(super) struct State {

    pub(super) settings: Rc<RefCell<export::ExportSettings>>,

    pub(super) button: Rc<RefCell<Option<gtk::Button>>>,
    pub(super) library_export: Rc<RefCell<Option<gtk::Button>>>,

    pub(super) copy: gio::SimpleAction,

    pub(super) copying: Rc<Cell<bool>>,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            settings: Rc::new(RefCell::new(export::ExportSettings::default())),
            button: Rc::new(RefCell::new(None)),
            library_export: Rc::new(RefCell::new(None)),
            copy: gio::SimpleAction::new_stateful(
                "copy-photo",
                Some(glib::VariantTy::UINT32),
                &export::COPY_EDGES[0].to_variant(),
            ),
            copying: Rc::new(Cell::new(false)),
        }
    }
}

pub(super) fn copy_menu() -> gio::Menu {
    let sizes = gio::Menu::new();
    for edge in export::COPY_EDGES {
        let item = gio::MenuItem::new(Some(&format!("{edge} px")), None);
        item.set_action_and_target_value(Some("win.copy-photo"), Some(&edge.to_variant()));
        sizes.append_item(&item);
    }
    sizes
}

pub(super) fn install_copy_action(state: &App, window: &adw::ApplicationWindow) {
    let copy = &state.export.copy;
    copy.set_state(&exporting::copy_edge(&state.catalog).to_variant());
    copy.connect_activate(glib::clone!(
        #[strong]
        state,
        move |action, edge| {
            let Some(edge) = edge.and_then(|edge| edge.get::<u32>()).filter(|edge| export::COPY_EDGES.contains(edge))
            else {
                return;
            };
            action.set_state(&edge.to_variant());
            exporting::keep_copy_edge(&state.catalog, edge);
            exporting::copy_photo(&state, exporting::copy_job(&state));
        }
    ));
    window.add_action(copy);
}

#[cfg(test)]
mod proof_tests {
    use super::*;

    #[test]
    fn a_proof_is_small_marked_and_gives_nothing_away() {
        let last = export::ExportSettings { creator: "Sam".into(), quality: 95, ..export::ExportSettings::default() };
        let proof = proof_settings(&last);
        assert!(proof.strip_location && proof.strip_serials && proof.no_ai_training);
        assert!(matches!(proof.size, export::Size::LongEdge(2048)) && proof.quality < 90);
        assert!(proof.watermark.on && proof.watermark.text == "Sam", "the watermark names the photographer");
        assert_eq!(proof.creator, "Sam");
    }
}
