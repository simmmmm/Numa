use super::*;
use numa::io::catalog::rules::{self, FolderRule};

const PREVIEW: i32 = 240;

pub(super) type Answer = Option<(FolderRule, Vec<PathBuf>, Vec<PathBuf>)>;
type Then = Box<dyn Fn(Answer)>;

pub(super) fn ask(
    state: &App,
    root: &Path,
    counted: Arc<numa::io::catalog::Walk>,
    told: Option<Rc<add_library::Told>>,
    then: impl Fn(Answer) + 'static,
) {
    if let Some(told) = told {
        wizard_list::ask(vec![root.to_path_buf()], None, counted, told, Box::new(then));
        return;
    }
    let (state, root) = (state.clone(), root.to_path_buf());

    glib::spawn_future_local(async move {
        let folders = count(&root, &counted).await;
        choose(&state, vec![root], folders, Box::new(then));
    });
}

pub(super) fn ask_known(
    state: &App,
    roots: Vec<PathBuf>,
    folders: Vec<(PathBuf, usize)>,
    told: Option<Rc<add_library::Told>>,
    then: impl Fn(Answer) + 'static,
) {
    match told {
        Some(told) => wizard_list::ask(roots, Some(folders), Arc::default(), told, Box::new(then)),
        None => choose(state, roots, folders, Box::new(then)),
    }
}

async fn count(root: &Path, counted: &numa::io::catalog::Walk) -> Vec<(PathBuf, usize)> {
    let first = root.to_path_buf();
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
    let mut folders = vec![(root.to_path_buf(), loose)];
    for top in rules::top_folders(root) {
        let found = gio::spawn_blocking(move || numa::io::catalog::photo_folders(&top)).await.unwrap_or_default();
        counted.read.fetch_add(found.iter().map(|(_, photos)| photos).sum(), std::sync::atomic::Ordering::Relaxed);
        folders.extend(found);
    }
    folders
}

fn choose(state: &App, roots: Vec<PathBuf>, folders: Vec<(PathBuf, usize)>, then: Then) {
    let libraries = rules::made_in(&roots, &folders, FolderRule::Every).libraries;
    if libraries.len() < 2 {
        let paths =
            if libraries.is_empty() { roots } else { libraries.into_iter().map(|(folder, _)| folder).collect() };
        then(Some((FolderRule::Every, paths, Vec::new())));
        return;
    }
    let left_out: Rc<RefCell<Vec<PathBuf>>> = Rc::default();

    let confirmed: Rc<Cell<bool>> = Rc::default();
    let then: Rc<RefCell<Option<Then>>> = Rc::new(RefCell::new(Some(then)));
    let cancelled: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        confirmed,
        #[strong]
        then,
        move || {
            if !confirmed.get() {
                if let Some(then) = then.borrow_mut().take() {
                    then(None);
                }
            }
        }
    ));
    let preview = preview(&roots);
    let close = host(state, &preview, cancelled);
    let Preview { add, shelves, foot, .. } = preview;
    let libraries = Rc::new(libraries);
    let changed: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        libraries,
        #[strong]
        left_out,
        #[weak]
        add,
        #[weak]
        foot,
        move || {
            let left_out = left_out.borrow();
            let kept: Vec<&(PathBuf, usize)> =
                libraries.iter().filter(|(folder, _)| !left_out.contains(folder)).collect();
            foot.set_text(&foot_line(kept.iter().map(|(_, count)| count).sum()));
            add.set_label(&add_label(kept.len()));
            add.set_sensitive(!kept.is_empty());
        }
    ));
    shelves.set_child(Some(&folders::dry_run(&libraries, &left_out, &changed)));
    changed();
    add.connect_clicked(move |_| {
        confirmed.set(true);
        close();
        let left_out = left_out.borrow().clone();
        let kept: Vec<PathBuf> =
            libraries.iter().map(|(folder, _)| folder.clone()).filter(|folder| !left_out.contains(folder)).collect();
        if let Some(then) = then.borrow_mut().take() {
            then(Some((FolderRule::Every, kept, left_out)));
        }
    });
}

fn host(state: &App, preview: &Preview, cancelled: Rc<dyn Fn()>) -> Rc<dyn Fn()> {
    let dialog = adw::Dialog::new();
    dialog.set_content_width(720);
    dialog.set_content_height(640);
    dialog.set_size_request(kit::DIALOG_LEAST.0, kit::DIALOG_LEAST.1);
    let header = kit::dialog_header(&dialog, &preview.add);
    header.set_show_title(false);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&preview.content));
    dialog.set_child(Some(&view));
    dialog.set_default_widget(Some(&preview.add));
    dialog.connect_closed(move |_| cancelled());
    dialog.present(Some(&state.stack));
    Rc::new(move || {
        dialog.close();
    })
}

struct Preview {
    content: gtk::Box,
    add: gtk::Button,
    shelves: gtk::ScrolledWindow,
    foot: gtk::Label,
}

fn heading_for(roots: &[PathBuf]) -> String {
    match roots {
        [root] => format!(
            "Your folders in {}",
            root.file_name().map_or_else(|| root.display().to_string(), |name| name.to_string_lossy().into_owned())
        ),
        _ => "Your folders".to_string(),
    }
}

fn preview(roots: &[PathBuf]) -> Preview {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);

    content.add_css_class("numa-content");
    content.set_margin_start(24);
    content.set_margin_end(24);
    content.set_margin_top(12);
    content.set_margin_bottom(24);
    let heading = gtk::Label::new(Some(&heading_for(roots)));
    heading.add_css_class("title-2");
    heading.set_wrap(true);
    content.append(&heading);
    let never = gtk::Label::new(Some("Untick any you do not want. Numa never moves or changes your folders."));
    never.add_css_class("dim-label");
    never.set_wrap(true);
    never.add_css_class("body");
    never.set_justify(gtk::Justification::Center);
    content.append(&never);

    let shelves = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .height_request(PREVIEW)
        .vexpand(true)
        .build();
    let frame = gtk::Frame::new(None);
    frame.add_css_class("view");
    frame.set_child(Some(&shelves));
    content.append(&frame);
    let foot = gtk::Label::new(None);
    foot.add_css_class("dim-label");
    foot.add_css_class("numeric");
    content.append(&foot);
    let add = kit::primary_button("Add Folders");
    Preview { content, add, shelves, foot }
}

fn foot_line(photos: usize) -> String {
    let photographs = match photos {
        1 => "1 photograph".to_string(),
        n => format!("{} photographs", places::grouped(n as i64)),
    };
    format!("{photographs} \u{b7} {}", rules::NOTHING_BEFORE_ADD)
}

pub(super) fn add_label(libraries: usize) -> String {
    match libraries {
        0 | 1 => "Add Folder".to_string(),
        n => format!("Add {n} Folders"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_foot_and_the_button_say_what_add_takes() {
        assert_eq!(foot_line(33), "33 photographs \u{b7} nothing is processed until you add");
        assert_eq!(add_label(17), "Add 17 Folders");
        assert_eq!(add_label(1), "Add Folder");
        assert_eq!(heading_for(&["/m/Trips".into()]), "Your folders in Trips");
    }
}
