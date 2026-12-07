use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use nada_core::{
    format_duration, HomeItem, QueueState, RepeatMode, SearchTab, StreamsResponse, Track,
};
use wasm_bindgen_futures::spawn_local;

mod api;

#[derive(Clone, PartialEq, Eq)]
enum ActiveView {
    Home,
    Search,
    Collection { title: String },
}

#[derive(Clone)]
struct ShelfData {
    key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    items: Vec<HomeItem>,
}

fn pick_playable_url(streams: &StreamsResponse, want_video: bool) -> Option<(String, bool)> {
    if want_video {
        if let Some(m) = streams.muxed.first() {
            return Some((m.url.clone(), true));
        }
    }
    if let Some(a) = streams.audio.first() {
        return Some((a.url.clone(), false));
    }
    streams.muxed.first().map(|m| (m.url.clone(), true))
}

#[component]
fn App() -> impl IntoView {
    let (auth_token, set_auth_token) = signal(api::load_auth_token());
    let (show_auth, set_show_auth) = signal(false);
    let (view, set_view) = signal(ActiveView::Home);
    let (search_query, set_search_query) = signal(String::new());
    let (search_tab, set_search_tab) = signal(SearchTab::Tracks);
    let (results, set_results) = signal(Vec::<Track>::new());
    let (loading, set_loading) = signal(false);
    let (error_msg, set_error_msg) = signal(Option::<String>::None);

    let (shelves, set_shelves) = signal(vec![
        ShelfData {
            key: "indonesia",
            title: "Lagu HITS Indonesia",
            subtitle: "Daily Top Music Videos — Indonesia",
            items: Vec::new(),
        },
        ShelfData {
            key: "international",
            title: "Chart Internasional",
            subtitle: "Daily Top Music Videos — Global",
            items: Vec::new(),
        },
        ShelfData {
            key: "releases",
            title: "Rilisan Baru",
            subtitle: "Album & Single Terbaru",
            items: Vec::new(),
        },
        ShelfData {
            key: "community",
            title: "Playlist Komunitas",
            subtitle: "Trending Community Playlists",
            items: Vec::new(),
        },
    ]);

    let (queue_state, set_queue_state) = signal(QueueState {
        autoplay: true,
        ..QueueState::default()
    });
    let (queue_open, set_queue_open) = signal(false);
    let (want_video, set_want_video) = signal(false);
    let (stream_url, set_stream_url) = signal(Option::<String>::None);
    let (is_video_stream, set_is_video_stream) = signal(false);
    let (is_playing, set_is_playing) = signal(false);
    let (current_time, set_current_time) = signal(0.0_f64);
    let (duration, set_duration) = signal(0.0_f64);
    let (volume, set_volume) = signal(0.85_f64);

    let audio_ref = NodeRef::<html::Audio>::new();
    let video_ref = NodeRef::<html::Video>::new();

    // Load home shelves on startup
    let load_home = move || {
        let tok = auth_token.get_untracked();
        let keys = ["indonesia", "international", "releases", "community"];
        for key in keys {
            let tok = tok.clone();
            spawn_local(async move {
                match api::fetch_home_section(key, &tok).await {
                    Ok(sec) => {
                        set_shelves.update(|list| {
                            if let Some(s) = list.iter_mut().find(|s| s.key == key) {
                                s.items = sec.items;
                            }
                        });
                    }
                    Err(e) => {
                        if e.contains("401") {
                            set_show_auth.set(true);
                        }
                        set_error_msg.set(Some(e));
                    }
                }
            });
        }
    };

    Effect::new(move |_| {
        load_home();
    });

    let start_track_at = move |tracks: Vec<Track>, index: usize| {
        let Some(track) = tracks.get(index).cloned() else {
            return;
        };
        set_queue_state.update(|qs| qs.set_queue(tracks, index));
        set_error_msg.set(None);
        set_loading.set(true);
        let tok = auth_token.get_untracked();
        let video_pref = want_video.get_untracked() || track.video;
        let vid = track.id.clone();

        spawn_local(async move {
            match api::fetch_streams(&vid, &tok).await {
                Ok(streams) => {
                    if let Some((url, is_vid)) = pick_playable_url(&streams, video_pref) {
                        set_is_video_stream.set(is_vid);
                        set_stream_url.set(Some(url));
                        set_is_playing.set(true);
                    } else {
                        set_error_msg.set(Some("Tidak ada stream yang dapat diputar.".to_string()));
                    }
                }
                Err(e) => set_error_msg.set(Some(e)),
            }
            set_loading.set(false);
        });
    };

    let play_index = move |idx: usize| {
        let qs = queue_state.get_untracked();
        let Some(track) = qs.queue.get(idx).cloned() else {
            return;
        };
        set_queue_state.update(|q| q.queue_index = Some(idx));
        set_loading.set(true);
        let tok = auth_token.get_untracked();
        let video_pref = want_video.get_untracked() || track.video;
        let vid = track.id.clone();

        spawn_local(async move {
            match api::fetch_streams(&vid, &tok).await {
                Ok(streams) => {
                    if let Some((url, is_vid)) = pick_playable_url(&streams, video_pref) {
                        set_is_video_stream.set(is_vid);
                        set_stream_url.set(Some(url));
                        set_is_playing.set(true);
                    }
                }
                Err(e) => set_error_msg.set(Some(e)),
            }
            set_loading.set(false);
        });
    };

    let on_next = move |manual: bool| {
        let qs = queue_state.get_untracked();
        if let Some(next_idx) = qs.next_index(manual) {
            play_index(next_idx);
        } else if qs.autoplay {
            if let Some(cur) = qs.current_track().cloned() {
                let tok = auth_token.get_untracked();
                spawn_local(async move {
                    if let Ok(radio_tracks) = api::fetch_radio(&cur.id, &tok).await {
                        if let Some(first_new) = radio_tracks
                            .into_iter()
                            .find(|t| t.id != cur.id)
                        {
                            let mut new_idx = 0;
                            set_queue_state.update(|q| {
                                q.queue.push(first_new);
                                new_idx = q.queue.len() - 1;
                            });
                            play_index(new_idx);
                        }
                    }
                });
            }
        }
    };

    let on_prev = move || {
        let qs = queue_state.get_untracked();
        if let Some(prev_idx) = qs.prev_index() {
            play_index(prev_idx);
        }
    };

    let toggle_play = move |_| {
        let playing = is_playing.get_untracked();
        if is_video_stream.get_untracked() {
            if let Some(el) = video_ref.get() {
                if playing {
                    let _ = el.pause();
                } else {
                    let _ = el.play();
                }
            }
        } else if let Some(el) = audio_ref.get() {
            if playing {
                let _ = el.pause();
            } else {
                let _ = el.play();
            }
        }
        set_is_playing.set(!playing);
    };

    let on_search_submit = move |e: ev::SubmitEvent| {
        e.prevent_default();
        let q = search_query.get_untracked();
        if q.trim().is_empty() {
            return;
        }
        let kind = match search_tab.get_untracked() {
            SearchTab::Tracks => "tracks",
            SearchTab::Videos => "videos",
        };
        let tok = auth_token.get_untracked();
        set_view.set(ActiveView::Search);
        set_loading.set(true);
        set_error_msg.set(None);
        spawn_local(async move {
            match api::fetch_search(&q, kind, &tok).await {
                Ok(tracks) => set_results.set(tracks),
                Err(err) => set_error_msg.set(Some(err)),
            }
            set_loading.set(false);
        });
    };

    let open_home_item = move |item: HomeItem| {
        if item.kind == "track" {
            start_track_at(vec![item.into_track()], 0);
            return;
        }
        let title = item.name.clone();
        let id = item.id.clone();
        let kind = item.kind.clone();
        let tok = auth_token.get_untracked();
        set_view.set(ActiveView::Collection { title });
        set_loading.set(true);
        set_error_msg.set(None);
        spawn_local(async move {
            match api::fetch_collection(&id, &kind, &tok).await {
                Ok(tracks) => set_results.set(tracks),
                Err(err) => set_error_msg.set(Some(err)),
            }
            set_loading.set(false);
        });
    };

    let on_seek = move |e: ev::Event| {
        let val = event_target_value(&e).parse::<f64>().unwrap_or(0.0);
        set_current_time.set(val);
        if is_video_stream.get_untracked() {
            if let Some(el) = video_ref.get() {
                el.set_current_time(val);
            }
        } else if let Some(el) = audio_ref.get() {
            el.set_current_time(val);
        }
    };

    let on_volume = move |e: ev::Event| {
        let val = event_target_value(&e).parse::<f64>().unwrap_or(0.85).clamp(0.0, 1.0);
        set_volume.set(val);
        if let Some(el) = audio_ref.get() {
            el.set_volume(val);
        }
        if let Some(el) = video_ref.get() {
            el.set_volume(val);
        }
    };

    view! {
        <div class="app-shell">
            <header class="topbar">
                <button class="brand" on:click=move |_| set_view.set(ActiveView::Home)>
                    "NADA"
                </button>
                <form class="search-form" on:submit=on_search_submit>
                    <input
                        class="search-input"
                        type="search"
                        placeholder="Cari lagu, artis, atau video..."
                        prop:value=move || search_query.get()
                        on:input=move |e| set_search_query.set(event_target_value(&e))
                    />
                    <button class="btn btn-accent" type="submit">"Cari"</button>
                </form>
                <button
                    class=move || if want_video.get() { "btn btn-active" } else { "btn" }
                    on:click=move |_| set_want_video.update(|v| *v = !*v)
                >
                    {move || if want_video.get() { "Video: ON" } else { "Audio" }}
                </button>
                <button class="btn" on:click=move |_| set_show_auth.update(|v| *v = !*v)>
                    "Token"
                </button>
            </header>

            <Show when=move || show_auth.get()>
                <div class="auth-panel">
                    <input
                        class="search-input"
                        type="password"
                        placeholder="NADA_AUTH_TOKEN (opsional)"
                        prop:value=move || auth_token.get()
                        on:input=move |e| set_auth_token.set(event_target_value(&e))
                    />
                    <button
                        class="btn btn-accent"
                        on:click=move |_| {
                            api::save_auth_token(&auth_token.get_untracked());
                            set_show_auth.set(false);
                            set_error_msg.set(None);
                            load_home();
                        }
                    >
                        "Simpan"
                    </button>
                </div>
            </Show>

            <Show when=move || error_msg.get().is_some()>
                <div class="status-banner">
                    {move || error_msg.get().unwrap_or_default()}
                </div>
            </Show>

            <Show when=move || is_video_stream.get() && stream_url.get().is_some()>
                <div class="video-stage">
                    <video
                        node_ref=video_ref
                        src=move || stream_url.get().unwrap_or_default()
                        autoplay=true
                        controls=true
                        playsinline=true
                        on:timeupdate=move |_| {
                            if let Some(el) = video_ref.get() {
                                set_current_time.set(el.current_time());
                                let d = el.duration();
                                if d.is_finite() { set_duration.set(d); }
                            }
                        }
                        on:ended=move |_| on_next(false)
                    />
                </div>
            </Show>

            <Show when=move || !is_video_stream.get()>
                <audio
                    node_ref=audio_ref
                    src=move || stream_url.get().unwrap_or_default()
                    autoplay=true
                    on:timeupdate=move |_| {
                        if let Some(el) = audio_ref.get() {
                            set_current_time.set(el.current_time());
                            let d = el.duration();
                            if d.is_finite() { set_duration.set(d); }
                        }
                    }
                    on:play=move |_| set_is_playing.set(true)
                    on:pause=move |_| set_is_playing.set(false)
                    on:ended=move |_| on_next(false)
                />
            </Show>

            {move || match view.get() {
                ActiveView::Home => view! {
                    <div>
                        <For
                            each=move || shelves.get()
                            key=|s| s.key
                            children=move |shelf| {
                                view! {
                                    <section class="shelf">
                                        <div class="shelf-header">
                                            <h2 class="shelf-title">{shelf.title}</h2>
                                            <span class="shelf-sub">{shelf.subtitle}</span>
                                        </div>
                                        <div class="card-grid">
                                            {shelf.items.into_iter().map(|item| {
                                                let cover = api::cover_proxy_url(item.cover.as_deref());
                                                let item_click = item.clone();
                                                view! {
                                                    <button class="card" on:click=move |_| open_home_item(item_click.clone())>
                                                        <img class="card-cover" src=cover loading="lazy" alt=item.name.clone() />
                                                        <div class="card-name">{item.name}</div>
                                                        <div class="card-artist">{item.artist}</div>
                                                    </button>
                                                }
                                            }).collect_view()}
                                        </div>
                                    </section>
                                }
                            }
                        />
                    </div>
                }.into_any(),
                ActiveView::Search | ActiveView::Collection { .. } => {
                    let heading = match view.get() {
                        ActiveView::Collection { title } => title,
                        _ => "Hasil Pencarian".to_string(),
                    };
                    let is_search = matches!(view.get(), ActiveView::Search);
                    view! {
                        <div>
                            <div class="shelf-header">
                                <h2 class="shelf-title">{heading}</h2>
                                <button class="btn" on:click=move |_| set_view.set(ActiveView::Home)>
                                    "Kembali ke Beranda"
                                </button>
                            </div>
                            <Show when=move || is_search>
                                <div class="tabs">
                                    <button
                                        class=move || if search_tab.get() == SearchTab::Tracks { "btn btn-active" } else { "btn" }
                                        on:click=move |_| set_search_tab.set(SearchTab::Tracks)
                                    >
                                        "Lagu"
                                    </button>
                                    <button
                                        class=move || if search_tab.get() == SearchTab::Videos { "btn btn-active" } else { "btn" }
                                        on:click=move |_| set_search_tab.set(SearchTab::Videos)
                                    >
                                        "Video"
                                    </button>
                                </div>
                            </Show>
                            <div class="track-list">
                                {move || {
                                    let all = results.get();
                                    let cur_id = queue_state.get().current_track().map(|t| t.id.clone());
                                    all.iter().enumerate().map(|(idx, track)| {
                                        let cover = api::cover_proxy_url(track.cover.as_deref());
                                        let all_clone = all.clone();
                                        let active = cur_id.as_deref() == Some(track.id.as_str());
                                        let dur_str = track.duration.map(|d| format_duration(d as f64)).unwrap_or_default();
                                        view! {
                                            <button
                                                class=if active { "track-row playing" } else { "track-row" }
                                                on:click=move |_| start_track_at(all_clone.clone(), idx)
                                            >
                                                <img class="track-thumb" src=cover loading="lazy" alt=track.name.clone() />
                                                <div class="track-meta">
                                                    <div class="card-name">{track.name.clone()}</div>
                                                    <div class="card-artist">{track.artist.clone()}</div>
                                                </div>
                                                <span class="track-dur">{dur_str}</span>
                                            </button>
                                        }
                                    }).collect_view()
                                }}
                            </div>
                        </div>
                    }.into_any()
                }
            }}

            <Show when=move || queue_open.get()>
                <div class="queue-drawer">
                    <div class="shelf-header">
                        <h3 class="shelf-title">"Antrean"</h3>
                        <button class="btn" on:click=move |_| set_queue_open.set(false)>"Tutup"</button>
                    </div>
                    <div class="track-list">
                        {move || {
                            let qs = queue_state.get();
                            qs.queue.into_iter().enumerate().map(|(idx, track)| {
                                let active = qs.queue_index == Some(idx);
                                view! {
                                    <button
                                        class=if active { "track-row playing" } else { "track-row" }
                                        on:click=move |_| play_index(idx)
                                    >
                                        <div class="track-meta">
                                            <div class="card-name">{track.name}</div>
                                            <div class="card-artist">{track.artist}</div>
                                        </div>
                                    </button>
                                }
                            }).collect_view()
                        }}
                    </div>
                </div>
            </Show>

            <footer class="player-dock">
                <div class="dock-row">
                    <div class="dock-now">
                        {move || {
                            if let Some(t) = queue_state.get().current_track().cloned() {
                                let cover = api::cover_proxy_url(t.cover.as_deref());
                                view! {
                                    <>
                                        <img class="track-thumb" src=cover alt=t.name.clone() />
                                        <div class="track-meta">
                                            <div class="card-name">{t.name}</div>
                                            <div class="card-artist">{t.artist}</div>
                                        </div>
                                    </>
                                }.into_any()
                            } else {
                                view! {
                                    <div class="track-meta">
                                        <div class="card-name">"Nada Web Player"</div>
                                        <div class="card-artist">
                                            {move || if loading.get() { "Memuat..." } else { "Pilih lagu untuk mulai memutar" }}
                                        </div>
                                    </div>
                                }.into_any()
                            }
                        }}
                    </div>

                    <div class="dock-controls">
                        <button
                            class=move || if queue_state.get().shuffle { "btn btn-active" } else { "btn" }
                            on:click=move |_| {
                                let seed = (js_sys::Date::now() as u64) ^ 0x517c_c1b7_2722_0a95;
                                set_queue_state.update(|q| q.toggle_shuffle(seed));
                            }
                        >
                            "Shuf"
                        </button>
                        <button class="btn" on:click=move |_| on_prev()>"Prev"</button>
                        <button class="btn btn-accent" on:click=toggle_play>
                            {move || if is_playing.get() { "Pause" } else { "Play" }}
                        </button>
                        <button class="btn" on:click=move |_| on_next(true)>"Next"</button>
                        <button
                            class=move || if queue_state.get().repeat != RepeatMode::Off { "btn btn-active" } else { "btn" }
                            on:click=move |_| set_queue_state.update(|q| q.repeat = q.repeat.next())
                        >
                            {move || match queue_state.get().repeat {
                                RepeatMode::Off => "Rep",
                                RepeatMode::All => "Rep All",
                                RepeatMode::One => "Rep 1",
                            }}
                        </button>
                        <button class="btn" on:click=move |_| set_queue_open.update(|v| *v = !*v)>
                            "Queue"
                        </button>
                    </div>
                </div>

                <div class="seek-row">
                    <span>{move || format_duration(current_time.get())}</span>
                    <input
                        type="range"
                        min="0"
                        max=move || duration.get().max(1.0).to_string()
                        step="0.5"
                        prop:value=move || current_time.get().to_string()
                        on:input=on_seek
                    />
                    <span>{move || format_duration(duration.get())}</span>
                    <input
                        type="range"
                        min="0"
                        max="1"
                        step="0.02"
                        style="max-width: 84px;"
                        prop:value=move || volume.get().to_string()
                        on:input=on_volume
                    />
                </div>
            </footer>
        </div>
    }
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}
