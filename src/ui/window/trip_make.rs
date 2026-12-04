use super::*;
use numa::io::catalog::Photo;
use numa::io::trip_plan::Proposal;

const PRINTS: usize = 6;
const PRINT: i32 = 56;

const READ_PART: usize = 200;

pub(super) fn of_library(state: &App, button: &gtk::Button) {
    button.connect_clicked(glib::clone!(
        #[strong] state,
        move |_| {
            if let Place::Library(library) = current_place(&state) {
                match state.catalog.photos(library.id, &numa::io::catalog::Filter::default()) {
                    Ok(photos) => ask(&state, photos),
                    Err(err) => state.toast(&err),
                }
            }
        }
    ));
}

pub(super) fn ask(state: &App, photos: Vec<Photo>) {
    if photos.is_empty() {
        state.toast("Select a photo first");
        return;
    }
    let dialog = adw::Dialog::new();
    dialog.set_title("Make a Trip");
    dialog.set_content_width(560);
    dialog.set_content_height(640);
    let make = kit::primary_button("Make Trip");
    make.set_tooltip_text(Some("Make Trip (Enter)"));
    make.set_sensitive(false);
    let header = kit::dialog_header(&dialog, &make);
    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    let (reading, said) = reading_page();
    stack.add_named(&reading, Some("reading"));
    let body = adw::ToolbarView::new();
    body.add_top_bar(&header);
    body.set_content(Some(&stack));
    dialog.set_child(Some(&body));
    dialog.set_default_widget(Some(&make));
    dialog.present(Some(&state.stack));
    let (state, photos) = (state.clone(), Rc::new(photos));
    glib::spawn_future_local(async move {
        let proposal = match proposed(&state, &photos, &said).await {
            Ok(proposal) => proposal,
            Err(err) => {
                dialog.close();
                return state.toast(&err);
            }
        };
        let (page, fields) = proposal_page(&state, &proposal);
        stack.add_named(&page, Some("proposal"));
        stack.set_visible_child_name("proposal");
        make.set_sensitive(!proposal.chapters.is_empty());
        let fields = Rc::new(fields);
        fields.name.grab_focus();
        let fields_kept = fields.clone();
        make.connect_clicked(glib::clone!(
            #[weak] dialog,
            move |_| {
                let mut taken = proposal.clone();
                for (chapter, field) in taken.chapters.iter_mut().zip(&fields_kept.chapters) {
                    chapter.name = field.text().trim().to_string();
                }
                dialog.close();
                made(&state, &fields_kept.name.text(), &taken);
            }
        ));
    });
}

fn reading_page() -> (gtk::Box, gtk::Label) {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
    page.set_valign(gtk::Align::Center);
    page.set_halign(gtk::Align::Center);
    let spinner = busy::spinner("Reading where these were taken");
    spinner.set_size_request(32, 32);
    page.append(&spinner);
    let said = gtk::Label::new(Some("Reading where these were taken…"));
    said.add_css_class("dim-label");
    said.add_css_class("numeric");
    page.append(&said);
    (page, said)
}

async fn proposed(state: &App, photos: &[Photo], said: &gtk::Label) -> Result<Proposal, String> {
    let first = state.catalog.propose_trip(photos)?;
    let unread = first.unread;
    if unread.is_empty() {
        return Ok(first.proposal);
    }
    let total = unread.len();
    for (part, batch) in unread.chunks(READ_PART).enumerate() {
        said.set_text(&format!("Reading where these were taken… {} of {}", places::grouped((part * READ_PART) as i64), places::grouped(total as i64)));
        let batch = batch.to_vec();
        let read = gio::spawn_blocking(move || numa::io::catalog::read_where(&batch)).await.unwrap_or_default();
        state.catalog.keep_where(&read)?;
    }
    Ok(state.catalog.propose_trip(photos)?.proposal)
}

struct Fields {
    name: adw::EntryRow,
    chapters: Vec<gtk::Entry>,
}

fn facts(proposal: &Proposal) -> String {
    let places = proposal.chapters.iter().filter(|chapter| chapter.place.is_some()).count();

    let first = proposal.chapters.iter().map(|chapter| chapter.first_day).min().unwrap_or(0);
    let days = proposal.chapters.iter().map(|chapter| chapter.last_day).max().map_or(0, |last| last - first + 1);
    let mut parts = Vec::new();
    if places > 0 {
        parts.push(if places == 1 { "1 place".to_string() } else { format!("{places} places") });
    }
    parts.push(if days == 1 { "1 day".to_string() } else { format!("{} days", places::grouped(days)) });
    parts.push(places::photos(proposal.count));
    parts.join(" · ")
}

fn proposal_page(state: &App, proposal: &Proposal) -> (gtk::ScrolledWindow, Fields) {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    column.set_margin_top(12);
    column.set_margin_bottom(24);
    column.set_margin_start(16);
    column.set_margin_end(16);
    let names = adw::PreferencesGroup::new();
    let name = adw::EntryRow::new();
    name.set_title("Name of the trip");
    name.set_text(&proposal.name);
    name.set_activates_default(true);
    names.add(&name);
    column.append(&names);
    let line = gtk::Label::new(Some(&facts(proposal)));
    line.add_css_class("caption");
    line.add_css_class("dim-label");
    line.add_css_class("numeric");
    line.set_xalign(0.0);
    column.append(&line);
    if !proposal.placed {
        let why = gtk::Label::new(Some("These photographs have no location, so each chapter is a run of days. Rename them as you like."));
        why.add_css_class("dim-label");
        why.set_wrap(true);
        why.set_xalign(0.0);
        column.append(&why);
    }
    column.append(&kit::section_header("Chapters"));
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    let mut chapters = Vec::new();
    for (at, chapter) in proposal.chapters.iter().enumerate() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.set_margin_top(12);
        row.set_margin_bottom(12);
        row.set_margin_start(12);
        row.set_margin_end(12);
        let mark = album_page::mark(at + 1, false, false);
        mark.set_valign(gtk::Align::Start);
        row.append(&mark);
        let words = gtk::Box::new(gtk::Orientation::Vertical, 4);
        words.set_hexpand(true);
        let field = gtk::Entry::new();
        field.set_text(&chapter.name);
        field.set_placeholder_text(Some("Name of the chapter"));
        field.set_max_length(numa::io::catalog::CHAPTER_NAME_LIMIT as i32);
        field.set_activates_default(true);
        field.update_property(&[gtk::accessible::Property::Label(&format!("Name of chapter {}", at + 1))]);
        words.append(&field);
        let days = numa::io::trip_plan::days_named(chapter.first_day, chapter.last_day, false);
        let said = gtk::Label::new(Some(&format!("{days} · {}", places::photos(chapter.ids.len()))));
        said.add_css_class("caption");
        said.add_css_class("dim-label");
        said.add_css_class("numeric");
        said.set_xalign(0.0);
        words.append(&said);
        words.append(&prints(state, &chapter.shown));
        row.append(&words);
        let item = gtk::ListBoxRow::new();
        item.set_activatable(false);
        item.set_child(Some(&row));
        list.append(&item);
        chapters.push(field);
    }
    column.append(&list);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_vexpand(true);
    let clamp = adw::Clamp::new();
    clamp.set_child(Some(&column));
    scroller.set_child(Some(&clamp));
    (scroller, Fields { name, chapters })
}

fn prints(state: &App, ids: &[i64]) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    for id in ids.iter().take(PRINTS) {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.set_can_shrink(true);
        picture.set_size_request(PRINT, PRINT);
        picture.set_overflow(gtk::Overflow::Hidden);
        picture.add_css_class("print");
        if let Some((path, mtime)) = state.catalog.file_of(*id) {
            let (wanted, shown) = (picture.downgrade(), picture.clone());
            thumbnail::load_thumbnail_while(&path, mtime, GRID_THUMB_EDGE, state.catalog.edits_json(*id).ok().flatten(), None, move || wanted.upgrade().is_some(), move |texture| shown.set_paintable(Some(&texture)));
        }
        row.append(&picture);
    }
    row
}

fn made(state: &App, name: &str, proposal: &Proposal) {
    let before = current_place(state);
    let key = match state.catalog.make_trip(name, proposal) {
        Ok(key) => key,
        Err(err) => return state.toast(&err),
    };
    refresh_places(state);
    show_place(state, Place::Album(key.clone()));
    album_round::after_a_round(state);
    let toast = adw::Toast::new("Trip made");
    toast.set_button_label(Some("Undo"));

    toast.set_timeout(10);
    let undoing = state.clone();
    toast.connect_button_clicked(move |_| {
        if let Err(err) = undoing.catalog.delete_album(&key) {
            return undoing.toast(&err);
        }
        undoing.libraries.album.key.replace(None);

        show_place(&undoing, before.clone());
        refresh_places(&undoing);
        album_round::after_a_round(&undoing);
        undoing.toast("Trip removed");
    });
    state.toasts.add_toast(toast);
}
