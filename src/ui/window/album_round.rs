use super::home::{account, curl, Running};
use super::*;
use numa::io::home::album_sync::{self, Call, Round};
use numa::io::home::sync;

thread_local! {

    static GOING: Cell<bool> = const { Cell::new(false) };

    static SENDING: Cell<Option<(usize, usize)>> = const { Cell::new(None) };

    static PAUSED: Cell<bool> = const { Cell::new(false) };

    static STOPPED: Cell<bool> = const { Cell::new(false) };

    static HELD: Cell<u32> = const { Cell::new(0) };

    static TRIP_GOING: Cell<bool> = const { Cell::new(false) };

    static TRIP_AGAIN: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn hold(state: &App, on: bool) {
    HELD.with(|held| held.set(if on { held.get() + 1 } else { held.get().saturating_sub(1) }));
    if !on {
        after_a_round(state);
    }
}

pub(super) fn sending() -> Option<(usize, usize)> {
    SENDING.get()
}

pub(super) fn paused() -> bool {
    PAUSED.get()
}

pub(super) fn set_paused(pause: bool) {
    PAUSED.set(pause);
    activity::changed();
}

pub(super) fn stop() {
    STOPPED.set(true);
    PAUSED.set(false);
    activity::changed();
}

fn say_sending(now: Option<(usize, usize)>) {
    SENDING.set(now);
    activity::changed();
}

pub(super) fn after_a_round(state: &App) {
    let state = state.clone();
    glib::spawn_future_local(async move { now(&state).await });
}

pub(super) async fn now(state: &App) {
    if HELD.with(Cell::get) > 0 {
        return;
    }
    if GOING.with(|going| going.replace(true)) {
        return;
    }

    let mut said = Ok((0, 0));
    for _ in 0..=AGAIN {
        match go(state).await {
            Ok(done) => {
                said = said.map(|(came, went)| (came + done.came, went + done.went));
                if !(done.more && may_send(state)) {
                    break;
                }
            }
            Err(err) => {
                said = Err(err);
                break;
            }
        }
    }
    match said {
        Ok((came, went)) if came + went > 0 => {
            log::info!("Numa Home: {came} albums changed here, {went} went up");
            refresh_places(state);

            if came > 0 && state.stack.visible_child_name().as_deref() == Some("album") {
                album_page::refill(state);
            }
        }
        Ok(_) => {}
        Err(err) => log::warn!("Numa Home, albums: {err}"),
    }
    GOING.with(|going| going.set(false));
}

pub(super) fn show(state: &App, album: &str) {
    let Some(call) = album_sync::show(&state.catalog, album) else { return };
    let (state, album, account) = (state.clone(), album.to_string(), account(state));
    glib::spawn_future_local(async move {
        let running: Running = Rc::default();
        let (status, _) =
            sync::status_and_body(&curl(sync::album_call(&account.address, &call), account.header(), &running).await);
        if let Err(err) = album_sync::showed(&state.catalog, &album, status) {
            log::warn!("Numa Home, Show to This Album's Viewers: {err}");
        }
        album_page::refill(&state);
    });
}

const AGAIN: usize = 5;

fn may_send(state: &App) -> bool {
    super::home_sync::allowed(state) && !paused() && !STOPPED.get()
}

async fn go(state: &App) -> Result<album_sync::Done, String> {
    let account = account(state);
    if !account.signed_in() {
        return Ok(album_sync::Done::default());
    }
    let running: Running = Rc::default();
    let ask = |calls: Vec<Call>| {
        let (account, running) = (account.clone(), running.clone());
        async move {
            let mut answers = Vec::with_capacity(calls.len());
            for call in &calls {
                answers.push(sync::status_and_body(
                    &curl(sync::album_call(&account.address, call), account.header(), &running).await,
                ));
            }
            answers
        }
    };
    let (mut round, first) = Round::begin(&state.catalog)?;
    let listed = ask(vec![first]).await;
    let docs = round.listed(&state.catalog, listed[0].0, &listed[0].1)?;
    let fetched = ask(docs).await;

    STOPPED.set(false);
    let files = if !paused() { round.to_hash(&state.catalog)? } else { Vec::new() };
    let hashes =
        gio::spawn_blocking(move || album_sync::hash_files(&files)).await.map_err(|_| "hashing stopped".to_string())?;
    let found = ask(round.lookup(&state.catalog, &hashes)?).await;
    round.originals(may_send(state));
    let sends = round.looked_up(&found)?;
    let stand_ins = round.stand_ins();
    gio::spawn_blocking(move || album_sync::make_stand_ins(&stand_ins)).await.map_err(|_| "stand-ins stopped".to_string())?;
    let mut sent = Vec::new();
    for call in sends.iter().take_while(|_| !paused() && !STOPPED.get()) {
        say_sending(Some((sent.len(), sends.len())));
        sent.extend(ask(vec![call.clone()]).await);
    }
    say_sending(None);
    round.sent(&sent);
    let ups = round.fetched(&state.catalog, &fetched)?;
    let answered = ask(ups).await;
    round.answered(&state.catalog, &answered)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum TripSaid {

    Kept,

    AtHome,

    Unreached,
}

const REACHED_AWAY: &str = "home-reached-from-away";

pub(super) fn reached_from_away(state: &App) -> bool {
    state.catalog.recall::<bool>(REACHED_AWAY).unwrap_or(false)
}

pub(super) async fn trip_now(state: &App, album: &str) -> TripSaid {
    let account = account(state);
    if !account.signed_in() {
        return TripSaid::Kept;
    }

    if TRIP_GOING.with(|going| going.replace(true)) {
        TRIP_AGAIN.set(true);
        return TripSaid::Kept;
    }
    let mut said = TripSaid::Kept;
    for _ in 0..3 {
        TRIP_AGAIN.set(false);
        said = trip_round(state, album, &account).await;
        if !TRIP_AGAIN.get() || said == TripSaid::Unreached {
            break;
        }
    }
    TRIP_GOING.with(|going| going.set(false));
    said
}

async fn trip_round(state: &App, album: &str, account: &numa::io::home::Account) -> TripSaid {
    let Ok(Some((mut round, first))) = Round::one(&state.catalog, album) else {
        now(state).await;
        return TripSaid::Kept;
    };
    let running: Running = Rc::default();
    let ask = |call: &Call| {
        let (account, running, call) = (account.clone(), running.clone(), call.clone());
        async move { sync::status_and_body(&curl(sync::album_call(&account.address, &call), account.header(), &running).await) }
    };
    let fetched = ask(&first).await;
    if fetched.0 == 0 {
        return TripSaid::Unreached;
    }
    let ups = match round.fetched(&state.catalog, &[fetched]) {
        Ok(ups) => ups,
        Err(err) => {
            log::warn!("Numa Home, the trip's round: {err}");
            return TripSaid::Kept;
        }
    };
    let mut answered = Vec::with_capacity(ups.len());
    for call in &ups {
        answered.push(ask(call).await);
    }

    let took = answered.iter().all(|(status, _)| (200..300).contains(status));
    let said = match round.answered(&state.catalog, &answered) {
        Ok(done) => {
            if done.came > 0 {
                refresh_places(state);
            }
            if took { TripSaid::AtHome } else { TripSaid::Kept }
        }
        Err(err) => {
            log::warn!("Numa Home, the trip's round: {err}");
            TripSaid::Kept
        }
    };

    if !reached_from_away(state) {
        let ping = Call { method: "GET", path: "reach/ping".into(), ..Call::default() };
        let (status, body) = ask(&ping).await;
        let ping: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        if status == 200 && (ping["outside"].as_bool() == Some(true) || ping["tailnet"].as_bool() == Some(true)) {
            state.catalog.remember(REACHED_AWAY, &true);
        }
    }
    said
}
