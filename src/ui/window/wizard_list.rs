use super::*;
use numa::io::catalog::rules::{self, FolderRule};
use std::collections::HashSet;

const FOLD_FROM: usize = 40;

type Then = Box<dyn Fn(folder_rules::Answer)>;

struct List {
    roots: Vec<PathBuf>,
    name: String,
    line: gtk::Label,
    groups: gtk::Box,
    cameras: gtk::Box,
    add: gtk::Button,
    libraries: RefCell<Vec<(PathBuf, usize)>>,
    left_out: RefCell<Vec<PathBuf>>,

    open: RefCell<HashSet<String>>,
    reading: Cell<bool>,
}

pub(super) fn ask(
    roots: Vec<PathBuf>,
    known: Option<Vec<(PathBuf, usize)>>,
    counted: Arc<numa::io::catalog::Walk>,
    told: Rc<add_library::Told>,
    then: Then,
) {
    let name = match roots.as_slice() {
        [root] => {
            root.file_name().map_or_else(|| root.display().to_string(), |name| name.to_string_lossy().into_owned())
        }
        _ => "Your folders".to_string(),
    };
    let (groups, cameras) =
        (gtk::Box::new(gtk::Orientation::Vertical, 12), gtk::Box::new(gtk::Orientation::Vertical, 12));
    let not_now = gtk::Button::with_label(wizard::NOT_NOW);
    let add = primary_button("Add Folders");
    let (page, line) = page_of(&groups, &cameras, &not_now, &add);
    let list = Rc::new(List {
        roots,
        name,
        line,
        groups,
        cameras,
        add,
        libraries: RefCell::default(),
        left_out: RefCell::default(),
        open: RefCell::default(),
        reading: Cell::new(true),
    });
    let gone = show(&page, &list, &not_now, told, then);
    glib::spawn_future_local(async move {
        let folders = match known {
            Some(folders) => folders,
            None => read(&list, &counted, &gone).await,
        };
        list.reading.set(false);
        fill(&list, &folders);
        if gone.get() {
            return;
        }
        let Ok(found) =
            gio::spawn_blocking(move || numa::io::catalog::cameras_of(&folders, numa::io::catalog::CAMERA_SAMPLE))
                .await
        else {
            return;
        };
        show_cameras(&list.cameras, &found);
    });
}

fn show(
    page: &gtk::Box,
    list: &Rc<List>,
    not_now: &gtk::Button,
    told: Rc<add_library::Told>,
    then: Then,
) -> Rc<Cell<bool>> {
    let confirmed: Rc<Cell<bool>> = Rc::default();
    let gone: Rc<Cell<bool>> = Rc::default();
    let then: Rc<RefCell<Option<Then>>> = Rc::new(RefCell::new(Some(then)));
    (told.page)(Some(page.upcast_ref()));
    if let Some(pages) = page.parent().and_downcast::<gtk::Stack>() {
        let (page, confirmed, gone, then) = (page.clone(), confirmed.clone(), gone.clone(), then.clone());
        pages.connect_visible_child_notify(move |pages| {
            if page.parent().is_some() && pages.visible_child().as_ref() != Some(page.upcast_ref()) {
                pages.remove(&page);
                gone.set(true);
                if !confirmed.get() {
                    if let Some(then) = then.borrow_mut().take() {
                        then(None);
                    }
                }
            }
        });
    }
    let on = told.clone();
    not_now.connect_clicked(move |_| (on.page)(None));
    let list = list.clone();
    list.add.clone().connect_clicked(move |_| {
        confirmed.set(true);
        (told.page)(None);
        let left_out = list.left_out.borrow().clone();
        let kept: Vec<PathBuf> = list
            .libraries
            .borrow()
            .iter()
            .map(|(folder, _)| folder.clone())
            .filter(|folder| !left_out.contains(folder))
            .collect();
        if let Some(then) = then.borrow_mut().take() {
            then(Some((FolderRule::Every, kept, left_out)));
        }
    });
    gone
}

async fn read(list: &Rc<List>, counted: &numa::io::catalog::Walk, gone: &Cell<bool>) -> Vec<(PathBuf, usize)> {
    let Some(root) = list.roots.first().cloned() else { return Vec::new() };
    let first = root.clone();
    let loose = gio::spawn_blocking(move || {
        std::fs::read_dir(&first)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().is_file() && raw::is_supported(&entry.path()))
            .count()
    })
    .await
    .unwrap_or(0);
    let mut folders = vec![(root.clone(), loose)];
    fill(list, &folders);
    for top in rules::top_folders(&root) {
        if gone.get() {
            break;
        }
        let found = gio::spawn_blocking(move || numa::io::catalog::photo_folders(&top)).await.unwrap_or_default();
        counted.read.fetch_add(found.iter().map(|(_, photos)| photos).sum(), std::sync::atomic::Ordering::Relaxed);
        folders.extend(found);
        fill(list, &folders);
    }
    folders
}

fn page_of(groups: &gtk::Box, cameras: &gtk::Box, not_now: &gtk::Button, add: &gtk::Button) -> (gtk::Box, gtk::Label) {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 24);

    column.add_css_class("numa-content");
    column.set_margin_top(12);
    column.set_margin_bottom(12);
    column.append(groups);
    cameras.set_visible(false);
    column.append(cameras);
    let clamp = adw::Clamp::builder().maximum_size(560).child(&column).build();
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&clamp).build();
    let (page, line) = wizard::step_page(wizard::PHOTOGRAPHS, "", &scroller);
    line.add_css_class("numeric");
    page.append(&wizard::button_row(&[not_now], add));
    (page, line)
}

fn fill(list: &Rc<List>, folders: &[(PathBuf, usize)]) {
    *list.libraries.borrow_mut() = rules::made_in(&list.roots, folders, FolderRule::Every).libraries;
    while let Some(child) = list.groups.first_child() {
        list.groups.remove(&child);
    }
    let libraries = list.libraries.borrow();
    let runs = by_parent(&libraries);
    let fold = libraries.len() >= FOLD_FROM;
    let folded = boxed();
    for (parent, run) in runs {
        if fold {
            folded.append(&folded_group(list, &parent, &run));
            continue;
        }
        list.groups.append(&kit::section_header(&parent));
        let rows = boxed();
        for (folder, count) in run {
            rows.append(&library_row(list, folder, *count));
        }
        list.groups.append(&rows);
    }
    if fold {
        list.groups.append(&folded);
    }
    drop(libraries);
    changed(list);
}

fn folded_group(list: &Rc<List>, parent: &str, run: &[&(PathBuf, usize)]) -> adw::ExpanderRow {
    let group = adw::ExpanderRow::new();

    libraries::set_row_title(&group, parent);
    group.set_subtitle(&libraries_words(run.len()));
    let total = count_label(run.iter().map(|(_, count)| count).sum());
    group.add_suffix(&total);
    for (folder, count) in run {
        group.add_row(&library_row(list, folder, *count));
    }
    group.set_expanded(list.open.borrow().contains(parent));
    let (open, parent) = (Rc::downgrade(list), parent.to_string());
    group.connect_expanded_notify(move |group| {
        let Some(list) = open.upgrade() else { return };
        let mut open = list.open.borrow_mut();
        match group.is_expanded() {
            true => open.insert(parent.clone()),
            false => open.remove(&parent),
        };
    });
    group
}

fn library_row(list: &Rc<List>, folder: &Path, count: usize) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    libraries::set_row_title(
        &row,
        &folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned()),
    );
    let tick = gtk::CheckButton::new();
    tick.set_active(!list.left_out.borrow().iter().any(|out| out == folder));
    tick.set_valign(gtk::Align::Center);
    row.add_prefix(&tick);
    row.set_activatable_widget(Some(&tick));
    row.add_suffix(&count_label(count));
    let (path, list) = (folder.to_path_buf(), Rc::downgrade(list));
    tick.connect_toggled(move |tick| {
        let Some(list) = list.upgrade() else { return };
        list.left_out.borrow_mut().retain(|one| *one != path);
        if !tick.is_active() {
            list.left_out.borrow_mut().push(path.clone());
        }
        changed(&list);
    });
    row
}

fn changed(list: &List) {
    let libraries = list.libraries.borrow();
    let left_out = list.left_out.borrow();
    let kept: Vec<&(PathBuf, usize)> = libraries.iter().filter(|(folder, _)| !left_out.contains(folder)).collect();
    list.line.set_text(&line_of(
        &list.name,
        libraries.iter().map(|(_, count)| count).sum(),
        libraries.len(),
        list.reading.get(),
    ));
    list.add.set_label(&folder_rules::add_label(kept.len()));
    list.add.set_sensitive(!list.reading.get() && !kept.is_empty());
}

fn line_of(name: &str, photos: usize, libraries: usize, reading: bool) -> String {
    let photographs = match photos {
        1 => "1 photograph".to_string(),
        n => format!("{} photographs", places::grouped(n as i64)),
    };
    let reading = if reading { " \u{b7} reading\u{2026}" } else { "" };
    match libraries {
        0 if !reading.is_empty() => format!("{name}{reading}"),
        0 => format!("{name} \u{b7} no photographs found"),
        _ => format!("{name} \u{b7} {photographs} in {}{reading}", libraries_words(libraries).to_lowercase()),
    }
}

fn libraries_words(libraries: usize) -> String {
    match libraries {
        1 => "1 folder".to_string(),
        n => format!("{} folders", places::grouped(n as i64)),
    }
}

fn by_parent(libraries: &[(PathBuf, usize)]) -> Vec<(String, Vec<&(PathBuf, usize)>)> {
    let mut runs: std::collections::BTreeMap<String, Vec<&(PathBuf, usize)>> = Default::default();
    for library in libraries {
        let parent = library
            .0
            .parent()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        runs.entry(parent).or_default().push(library);
    }
    let mut runs: Vec<_> = runs.into_iter().collect();
    runs.reverse();
    for (_, run) in &mut runs {
        run.sort_by_key(|(folder, _)| folder.file_name().map(|name| name.to_string_lossy().to_lowercase()));
    }
    runs
}

fn count_label(count: usize) -> gtk::Label {
    let label = gtk::Label::new(Some(&places::grouped(count as i64)));
    label.add_css_class("dim-label");
    label.add_css_class("numeric");
    label
}

fn boxed() -> gtk::ListBox {
    let rows = gtk::ListBox::new();
    rows.add_css_class("boxed-list");
    rows.set_selection_mode(gtk::SelectionMode::None);
    rows
}

fn show_cameras(place: &gtk::Box, cameras: &numa::io::catalog::Cameras) {
    let rows = boxed();
    for (profiled, title, subtitle) in [
        (true, "Camera profile found", None),
        (false, "Colour from the file", Some("The camera's own colour, which is fine")),
    ] {
        let names: Vec<&str> =
            cameras.cameras.iter().filter(|(_, (_, has))| *has == profiled).map(|(name, _)| name.as_str()).collect();
        if names.is_empty() {
            continue;
        }
        let row = adw::ExpanderRow::new();
        row.set_title(title);
        if let Some(subtitle) = subtitle {
            row.set_subtitle(subtitle);
        }
        row.add_suffix(&count_label(names.len()));
        for name in names {
            let camera = adw::ActionRow::new();
            libraries::set_row_title(&camera, name);
            row.add_row(&camera);
        }
        rows.append(&row);
    }
    if cameras.unread > 0 {
        let row = adw::ActionRow::new();
        row.set_title(if cameras.unread == 1 { "RAW file Numa cannot read" } else { "RAW files Numa cannot read" });
        row.set_subtitle(&format!("Of {} looked at", cameras.sampled));
        row.add_suffix(&count_label(cameras.unread));
        rows.append(&row);
    }
    if rows.first_child().is_none() {
        return;
    }
    place.append(&kit::section_header("Cameras"));
    place.append(&rows);
    place.set_visible(true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_says_where_how_many_and_in_how_many_libraries() {
        assert_eq!(line_of("Trips", 43, 6, false), "Trips \u{b7} 43 photographs in 6 folders");
        assert_eq!(line_of("Card", 1, 1, false), "Card \u{b7} 1 photograph in 1 folder");
        assert_eq!(line_of("Trips", 0, 0, true), "Trips \u{b7} reading\u{2026}");
        assert_eq!(line_of("Empty", 0, 0, false), "Empty \u{b7} no photographs found");
    }

    #[test]
    fn a_folder_called_a_and_b_is_no_markup() {
        if adw::init().is_err() {
            eprintln!("no display: a_folder_called_a_and_b_is_no_markup skipped");
            return;
        }
        let list = Rc::new(List {
            roots: vec!["/t".into()],
            name: "t".into(),
            line: gtk::Label::new(None),
            groups: gtk::Box::new(gtk::Orientation::Vertical, 0),
            cameras: gtk::Box::new(gtk::Orientation::Vertical, 0),
            add: gtk::Button::new(),
            libraries: RefCell::default(),
            left_out: RefCell::default(),
            open: RefCell::default(),
            reading: Cell::new(false),
        });
        let inside = (PathBuf::from("/t/A & B/Rome"), 3);
        let group = folded_group(&list, "A & B", &[&inside]);
        assert!(!group.uses_markup());
        assert_eq!(group.title(), "A & B");
        let row = library_row(&list, Path::new("/t/2024/A & B"), 1);
        assert!(!row.uses_markup());
        assert_eq!(row.title(), "A & B");
    }

    #[test]
    fn libraries_are_shelved_by_year_newest_first() {
        let libraries = vec![("/t/2024/Rome".into(), 3), ("/t/2025/Alps".into(), 2), ("/t/2024/Algarve".into(), 1)];
        let runs = by_parent(&libraries);
        assert_eq!(runs.iter().map(|(parent, _)| parent.as_str()).collect::<Vec<_>>(), ["2025", "2024"]);
        assert_eq!(runs[1].1[0].0, PathBuf::from("/t/2024/Algarve"));
    }
}
