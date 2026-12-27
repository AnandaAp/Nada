use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use nada_core::{
    format_duration, format_subscriber_count, target_video_height, AlbumDetail, AlbumSummary,
    ArtistDetail, ArtistSummary, HomeItem, Language, RepeatMode, SearchTab, StreamsResponse, Track,
    VideoQualityPref,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

mod api;
mod browser;
mod icons;
mod storage;

#[derive(Clone, PartialEq, Eq)]
enum ActiveView {
    Home,
    Search,
    Library,
    LikedTracks,
    Playlist { id: String },
    Lyrics,
    Profile,
    Queue,
    Settings,
    Collection { title: String },
    Album { title: String },
    Artist { title: String },
}

#[derive(Clone)]
struct ShelfData {
    key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    loading: bool,
    items: Vec<HomeItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MediaSourcePlan {
    AudioOnly { audio_url: String },
    MuxedVideo { video_url: String, quality: String },
    SplitDash { video_url: String, audio_url: String, quality: String },
}

fn pick_media_plan(
    streams: &StreamsResponse,
    want_video: bool,
    quality_pref: VideoQualityPref,
) -> Option<MediaSourcePlan> {
    if !want_video {
        if let Some(a) = streams.audio.first() {
            return Some(MediaSourcePlan::AudioOnly {
                audio_url: a.url.clone(),
            });
        }
        return streams.muxed.first().map(|m| MediaSourcePlan::MuxedVideo {
            video_url: m.url.clone(),
            quality: m.quality.clone(),
        });
    }

    let target_h = target_video_height(quality_pref, 0);

    // Prefer DASH split stream (video_only + audio) when higher quality is available
    if let Some(best_audio) = streams.audio.first() {
        let mut candidates: Vec<_> = streams
            .video_only
            .iter()
            .filter(|v| v.height <= 1080)
            .collect();
        candidates.sort_by_key(|v| {
            let penalty = if v.height <= target_h { 0u32 } else { 1000u32 };
            let dist = (v.height as i32 - target_h as i32).unsigned_abs();
            (penalty, dist)
        });
        if let Some(best_vid) = candidates.first() {
            if best_vid.height >= 480 {
                return Some(MediaSourcePlan::SplitDash {
                    video_url: best_vid.url.clone(),
                    audio_url: best_audio.url.clone(),
                    quality: format!("{}p", best_vid.height),
                });
            }
        }
    }

    // Fallback to muxed video stream
    let mut muxed: Vec<_> = streams.muxed.iter().filter(|v| v.height <= 1080).collect();
    muxed.sort_by_key(|v| {
        let penalty = if v.height <= target_h { 0u32 } else { 1000u32 };
        let dist = (v.height as i32 - target_h as i32).unsigned_abs();
        (penalty, dist)
    });
    if let Some(m) = muxed.first() {
        return Some(MediaSourcePlan::MuxedVideo {
            video_url: m.url.clone(),
            quality: if m.height > 0 {
                format!("{}p", m.height)
            } else {
                m.quality.clone()
            },
        });
    }

    streams.audio.first().map(|a| MediaSourcePlan::AudioOnly {
        audio_url: a.url.clone(),
    })
}

#[component]
fn App() -> impl IntoView {
    let initial_prefs = storage::load_prefs();

    let (auth_token, set_auth_token) = signal(api::load_auth_token());
    let (show_auth, set_show_auth) = signal(false);
    let (view, set_view) = signal(ActiveView::Home);
    let (search_query, set_search_query) = signal(String::new());
    let (search_tab, set_search_tab) = signal(SearchTab::Tracks);
    let (results, set_results) = signal(Vec::<Track>::new());
    let (album_results, set_album_results) = signal(Vec::<AlbumSummary>::new());
    let (artist_results, set_artist_results) = signal(Vec::<ArtistSummary>::new());
    let (album_detail, set_album_detail) = signal(Option::<AlbumDetail>::None);
    let (artist_detail, set_artist_detail) = signal(Option::<ArtistDetail>::None);
    let (loading, set_loading) = signal(false);
    let (error_msg, set_error_msg) = signal(Option::<String>::None);
    let (toast_msg, set_toast_msg) = signal(Option::<String>::None);
    let (toast_seq, set_toast_seq) = signal(0u64);

    let (shelves, set_shelves) = signal(vec![
        ShelfData {
            key: "indonesia",
            title: "Lagu HITS Indonesia",
            subtitle: "Daily Top Music Videos - Indonesia",
            loading: true,
            items: Vec::new(),
        },
        ShelfData {
            key: "international",
            title: "Chart Internasional",
            subtitle: "Daily Top Music Videos - Global",
            loading: true,
            items: Vec::new(),
        },
        ShelfData {
            key: "releases",
            title: "Rilisan Baru",
            subtitle: "Album & Single Terbaru",
            loading: true,
            items: Vec::new(),
        },
        ShelfData {
            key: "community",
            title: "Playlist Komunitas",
            subtitle: "Trending Community Playlists",
            loading: true,
            items: Vec::new(),
        },
    ]);

    let (queue_state, set_queue_state) = signal(initial_prefs.into_queue_state());
    let (queue_open, set_queue_open) = signal(false);
    let (want_video, set_want_video) = signal(initial_prefs.want_video);
    let (video_quality, set_video_quality) = signal(initial_prefs.video_quality);
    let (language, set_language) = signal(initial_prefs.language);
    let (active_streams, set_active_streams) = signal(Option::<StreamsResponse>::None);
    let (media_plan, set_media_plan) = signal(Option::<MediaSourcePlan>::None);
    let (is_playing, set_is_playing) = signal(false);
    let (buffering, set_buffering) = signal(false);
    let (video_stalled, set_video_stalled) = signal(false);
    let (current_time, set_current_time) = signal(0.0_f64);
    let (duration, set_duration) = signal(0.0_f64);
    let (volume, set_volume) = signal(initial_prefs.volume);
    let (pre_mute_volume, set_pre_mute_volume) = signal(initial_prefs.volume.max(0.2));
    let (liked_tracks, set_liked_tracks) = signal(initial_prefs.liked_tracks.clone());
    let (playlists, set_playlists) = signal(initial_prefs.playlists.clone());
    let (recent_searches, set_recent_searches) = signal(initial_prefs.recent_searches.clone());
    let (new_pl_name, set_new_pl_name) = signal(String::new());
    let (new_pl_desc, set_new_pl_desc) = signal(String::new());
    let (playlist_modal_track, set_playlist_modal_track) = signal(Option::<Track>::None);
    let (add_pl_query, set_add_pl_query) = signal(String::new());
    let (show_create_modal, set_show_create_modal) = signal(false);
    let (create_seed_track, set_create_seed_track) = signal(Option::<Track>::None);
    let (pinned_ids, set_pinned_ids) = signal(Vec::<String>::new());
    let (dragging_idx, set_dragging_idx) = signal(Option::<usize>::None);
    let (drop_over_idx, set_drop_over_idx) = signal(Option::<usize>::None);
    let (onboarding_done, set_onboarding_done) = signal(initial_prefs.onboarding_done);
    let (profile_name, set_profile_name) = signal(initial_prefs.profile_name.clone());
    let (profile_name_draft, set_profile_name_draft) = signal(initial_prefs.profile_name.clone());
    let (taste_genres, set_taste_genres) = signal(initial_prefs.taste_genres.clone());
    let (total_listen_secs, set_total_listen_secs) = signal(initial_prefs.total_listen_secs);
    let (last_listen_pos, set_last_listen_pos) = signal(0.0_f64);
    let (total_plays, set_total_plays) = signal(initial_prefs.total_plays);
    let (artist_plays, set_artist_plays) = signal(initial_prefs.artist_plays.clone());
    let (lyrics_data, set_lyrics_data) = signal(Option::<api::LyricsData>::None);
    let (lyrics_loading, set_lyrics_loading) = signal(false);
    let (lyrics_error, set_lyrics_error) = signal(Option::<String>::None);
    let (lyrics_track_id, set_lyrics_track_id) = signal(String::new());
    let (backup_modal_open, set_backup_modal_open) = signal(false);
    let (backup_json_text, set_backup_json_text) = signal(String::new());
    let (context_menu, set_context_menu) = signal(Option::<(f64, f64, Track, bool)>::None);

    let audio_ref = NodeRef::<html::Audio>::new();
    let video_ref = NodeRef::<html::Video>::new();

    let show_toast = move |msg: &str| {
        let next_seq = toast_seq.get_untracked().wrapping_add(1);
        set_toast_seq.set(next_seq);
        set_toast_msg.set(Some(msg.to_string()));
        if let Some(win) = web_sys::window() {
            let cb = Closure::once(move || {
                if toast_seq.get_untracked() == next_seq {
                    set_toast_msg.set(None);
                }
            });
            let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                cb.as_ref().unchecked_ref(),
                2800,
            );
            cb.forget();
        }
    };

    // Persist preferences to localStorage whenever state changes
    Effect::new(move |_| {
        let qs = queue_state.get();
        let prefs = storage::WebPrefs {
            volume: volume.get(),
            repeat: qs.repeat,
            shuffle: qs.shuffle,
            autoplay: qs.autoplay,
            want_video: want_video.get(),
            video_quality: video_quality.get(),
            language: language.get(),
            queue: qs.queue,
            original_queue: qs.original_queue,
            queue_index: qs.queue_index,
            liked_tracks: liked_tracks.get(),
            playlists: playlists.get(),
            recent_searches: recent_searches.get(),
            onboarding_done: onboarding_done.get(),
            profile_name: profile_name.get(),
            taste_genres: taste_genres.get(),
            total_listen_secs: total_listen_secs.get(),
            total_plays: total_plays.get(),
            artist_plays: artist_plays.get(),
        };
        storage::save_prefs(&prefs);
    });

    // Update Media Session playbackState
    Effect::new(move |_| {
        browser::set_media_session_playback_state(is_playing.get());
    });

    // Keep volume synced on active HTML5 media elements
    Effect::new(move |_| {
        let v = volume.get();
        if let Some(el) = audio_ref.get() {
            el.set_volume(v);
        }
        if let Some(el) = video_ref.get() {
            let muted = matches!(media_plan.get(), Some(MediaSourcePlan::SplitDash { .. }));
            el.set_muted(muted);
            if !muted {
                el.set_volume(v);
            }
        }
    });

    let (home_load_seq, set_home_load_seq) = signal(0u64);
    let load_home = move || {
        let seq = home_load_seq.get_untracked().wrapping_add(1);
        set_home_load_seq.set(seq);
        let tok = auth_token.get_untracked();
        let keys = ["indonesia", "international", "releases", "community"];
        set_shelves.update(|list| {
            for s in list.iter_mut() {
                s.loading = true;
            }
        });
        spawn_local(async move {
            for (idx, key) in keys.iter().copied().enumerate() {
                if home_load_seq.get_untracked() != seq {
                    return;
                }
                if idx > 0 {
                    if let Some(win) = web_sys::window() {
                        let promise = js_sys::Promise::new(&mut |resolve, _reject| {
                            let cb = Closure::once_into_js(move || {
                                let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
                            });
                            let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                                cb.unchecked_ref(),
                                250,
                            );
                        });
                        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                    }
                    if home_load_seq.get_untracked() != seq {
                        return;
                    }
                }
                match api::fetch_home_section(key, &tok).await {
                    Ok(sec) => {
                        if home_load_seq.get_untracked() != seq {
                            return;
                        }
                        set_shelves.update(|list| {
                            if let Some(s) = list.iter_mut().find(|s| s.key == key) {
                                s.items = sec.items;
                                s.loading = false;
                            }
                        });
                    }
                    Err(e) => {
                        if home_load_seq.get_untracked() != seq {
                            return;
                        }
                        let abort_rest = e.contains("401") || e.contains("503");
                        set_shelves.update(|list| {
                            for s in list.iter_mut() {
                                if s.key == key || abort_rest {
                                    s.loading = false;
                                }
                            }
                        });
                        if e.contains("401") {
                            set_show_auth.set(true);
                        }
                        set_error_msg.set(Some(e));
                        if abort_rest {
                            return;
                        }
                    }
                }
            }
        });
    };

    Effect::new(move |_| {
        load_home();
    });

    let resolve_and_play = move |track: Track| {
        set_error_msg.set(None);
        set_loading.set(true);
        set_buffering.set(true);
        set_video_stalled.set(false);

        let cover_url = api::cover_proxy_url(track.cover.as_deref());
        browser::set_media_session_metadata(&track.name, &track.artist, &cover_url);

        let tok = auth_token.get_untracked();
        let video_pref = want_video.get_untracked() || track.video;
        let q_pref = video_quality.get_untracked();
        let vid = track.id.clone();

        spawn_local(async move {
            match api::fetch_streams(&vid, &tok).await {
                Ok(streams) => {
                    if let Some(plan) = pick_media_plan(&streams, video_pref, q_pref) {
                        set_active_streams.set(Some(streams));
                        set_media_plan.set(Some(plan));
                        set_is_playing.set(true);
                    } else {
                        set_error_msg.set(Some("Tidak ada stream yang dapat diputar.".to_string()));
                        set_buffering.set(false);
                    }
                }
                Err(e) => {
                    set_error_msg.set(Some(e));
                    set_buffering.set(false);
                }
            }
            set_loading.set(false);
        });
    };

    let start_track_at = move |tracks: Vec<Track>, index: usize| {
        let Some(track) = tracks.get(index).cloned() else {
            return;
        };
        set_pinned_ids.set(Vec::new());
        set_queue_state.update(|qs| qs.set_queue(tracks, index));
        resolve_and_play(track);
    };

    let fetch_lyrics_for = move |track: Track| {
        if lyrics_track_id.get_untracked() == track.id && (lyrics_data.get_untracked().is_some() || lyrics_loading.get_untracked()) {
            return;
        }
        let tid = track.id.clone();
        set_lyrics_track_id.set(tid.clone());
        set_lyrics_loading.set(true);
        set_lyrics_error.set(None);
        set_lyrics_data.set(None);
        spawn_local(async move {
            let res = api::fetch_lyrics(&track.name, &track.artist).await;
            if lyrics_track_id.get_untracked() != tid {
                return;
            }
            set_lyrics_loading.set(false);
            match res {
                Ok(data) => set_lyrics_data.set(data),
                Err(e) => set_lyrics_error.set(Some(e)),
            }
        });
    };

    let play_index = move |idx: usize| {
        let qs = queue_state.get_untracked();
        let Some(track) = qs.queue.get(idx).cloned() else {
            return;
        };
        set_total_plays.update(|n| *n = n.saturating_add(1));
        if !track.artist.trim().is_empty() {
            set_artist_plays.update(|m| {
                *m.entry(track.artist.clone()).or_insert(0) += 1;
            });
        }
        if matches!(view.get_untracked(), ActiveView::Lyrics) {
            fetch_lyrics_for(track.clone());
        }
        set_queue_state.update(|q| q.queue_index = Some(idx));
        resolve_and_play(track);
    };

    let set_playback = move |play: bool| {
        match media_plan.get_untracked() {
            Some(MediaSourcePlan::SplitDash { .. }) => {
                if let Some(a) = audio_ref.get() {
                    if play { let _ = a.play(); } else { let _ = a.pause(); }
                }
                if let Some(v) = video_ref.get() {
                    if play { let _ = v.play(); } else { let _ = v.pause(); }
                }
            }
            Some(MediaSourcePlan::MuxedVideo { .. }) => {
                if let Some(v) = video_ref.get() {
                    if play { let _ = v.play(); } else { let _ = v.pause(); }
                }
            }
            Some(MediaSourcePlan::AudioOnly { .. }) => {
                if let Some(a) = audio_ref.get() {
                    if play { let _ = a.play(); } else { let _ = a.pause(); }
                }
            }
            None => {
                if play {
                    if let Some(idx) = queue_state.get_untracked().queue_index {
                        play_index(idx);
                        return;
                    }
                }
            }
        }
        set_is_playing.set(play);
    };

    let seek_to = move |target: f64| {
        let dur = duration.get_untracked();
        let clamped = if dur > 0.0 {
            target.clamp(0.0, dur)
        } else {
            target.max(0.0)
        };
        set_current_time.set(clamped);
        if let Some(a) = audio_ref.get() {
            a.set_current_time(clamped);
        }
        if let Some(v) = video_ref.get() {
            v.set_current_time(clamped);
        }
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
                        if let Some(first_new) = radio_tracks.into_iter().find(|t| t.id != cur.id) {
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
        if current_time.get_untracked() > 3.0 {
            seek_to(0.0);
            return;
        }
        let qs = queue_state.get_untracked();
        if let Some(prev_idx) = qs.prev_index() {
            play_index(prev_idx);
        }
    };

    // Register Media Session OS/Lock-screen controls once
    Effect::new(move |_| {
        let cb_play = Closure::<dyn Fn()>::new(move || set_playback(true));
        let cb_pause = Closure::<dyn Fn()>::new(move || set_playback(false));
        let cb_prev = Closure::<dyn Fn()>::new(move || on_prev());
        let cb_next = Closure::<dyn Fn()>::new(move || on_next(true));
        browser::register_media_session_handlers(
            cb_play.as_ref().unchecked_ref(),
            cb_pause.as_ref().unchecked_ref(),
            cb_prev.as_ref().unchecked_ref(),
            cb_next.as_ref().unchecked_ref(),
        );
        cb_play.forget();
        cb_pause.forget();
        cb_prev.forget();
        cb_next.forget();
    });

    // Global keyboard shortcuts matching desktop Nada (Space, Left/Right, R, S, M, F)
    Effect::new(move |_| {
        let Some(win) = web_sys::window() else { return };
        let on_keydown = Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
            if e.key() == "Escape" {
                set_context_menu.set(None);
                set_playlist_modal_track.set(None);
                set_show_create_modal.set(false);
                set_backup_modal_open.set(false);
                return;
            }
            if browser::is_typing_in_input() || e.ctrl_key() || e.alt_key() || e.meta_key() {
                return;
            }
            match e.key().as_str() {
                " " => {
                    e.prevent_default();
                    let next = !is_playing.get_untracked();
                    set_playback(next);
                }
                "ArrowRight" => {
                    e.prevent_default();
                    seek_to(current_time.get_untracked() + 5.0);
                }
                "ArrowLeft" => {
                    e.prevent_default();
                    seek_to(current_time.get_untracked() - 5.0);
                }
                "r" | "R" => {
                    let mut next_mode = RepeatMode::Off;
                    set_queue_state.update(|q| {
                        q.repeat = q.repeat.next();
                        next_mode = q.repeat;
                    });
                    let label = match next_mode {
                        RepeatMode::Off => "Repeat: Mati",
                        RepeatMode::All => "Repeat: Semua",
                        RepeatMode::One => "Repeat: Satu",
                    };
                    show_toast(label);
                }
                "s" | "S" => {
                    let seed = (js_sys::Date::now() as u64) ^ 0x517c_c1b7_2722_0a95;
                    let mut active = false;
                    set_queue_state.update(|q| {
                        q.toggle_shuffle(seed);
                        active = q.shuffle;
                    });
                    show_toast(if active { "Shuffle aktif" } else { "Shuffle mati" });
                }
                "m" | "M" => {
                    let cur = volume.get_untracked();
                    if cur > 0.001 {
                        set_pre_mute_volume.set(cur);
                        set_volume.set(0.0);
                        show_toast("Mute");
                    } else {
                        set_volume.set(pre_mute_volume.get_untracked().max(0.2));
                        show_toast("Unmute");
                    }
                }
                "f" | "F" => {
                    if let Some(v) = video_ref.get() {
                        let _ = browser::request_video_fullscreen(&v);
                    }
                }
                _ => {}
            }
        });
        let _ = win.add_event_listener_with_callback("keydown", on_keydown.as_ref().unchecked_ref());
        on_keydown.forget();
    });

    let apply_quality = move |q: VideoQualityPref| {
        set_video_quality.set(q);
        show_toast(&format!("Kualitas video: {}", q.label()));
        if let Some(streams) = active_streams.get_untracked() {
            let resume_at = current_time.get_untracked();
            if let Some(plan) = pick_media_plan(&streams, true, q) {
                set_media_plan.set(Some(plan));
                set_buffering.set(true);
                if resume_at > 0.5 {
                    if let Some(win) = web_sys::window() {
                        let cb = Closure::once(move || seek_to(resume_at));
                        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                            cb.as_ref().unchecked_ref(),
                            250,
                        );
                        cb.forget();
                    }
                }
            }
        }
    };

    let run_search = move || {
        let q = search_query.get_untracked();
        let q_trim = q.trim().to_string();
        if q_trim.is_empty() {
            return;
        }
        set_recent_searches.update(|list| {
            list.retain(|x| !x.eq_ignore_ascii_case(&q_trim));
            list.insert(0, q_trim.clone());
            list.truncate(6);
        });
        let tab = search_tab.get_untracked();
        let tok = auth_token.get_untracked();
        set_view.set(ActiveView::Search);
        set_loading.set(true);
        set_error_msg.set(None);
        spawn_local(async move {
            match tab {
                SearchTab::Tracks | SearchTab::Videos => {
                    let kind = if tab == SearchTab::Videos { "videos" } else { "tracks" };
                    match api::fetch_search(&q, kind, &tok).await {
                        Ok(tracks) => set_results.set(tracks),
                        Err(err) => set_error_msg.set(Some(err)),
                    }
                }
                SearchTab::Albums => match api::fetch_search_albums(&q, &tok).await {
                    Ok(albums) => set_album_results.set(albums),
                    Err(err) => set_error_msg.set(Some(err)),
                },
                SearchTab::Artists => match api::fetch_search_artists(&q, &tok).await {
                    Ok(artists) => set_artist_results.set(artists),
                    Err(err) => set_error_msg.set(Some(err)),
                },
            }
            set_loading.set(false);
        });
    };

    let on_search_submit = move |e: ev::SubmitEvent| {
        e.prevent_default();
        run_search();
    };

    let open_album = move |id: String, title: String| {
        let tok = auth_token.get_untracked();
        set_view.set(ActiveView::Album { title });
        set_album_detail.set(None);
        set_results.set(Vec::new());
        set_loading.set(true);
        set_error_msg.set(None);
        spawn_local(async move {
            match api::fetch_album(&id, &tok).await {
                Ok(detail) => {
                    set_results.set(detail.tracks.clone());
                    set_album_detail.set(Some(detail));
                }
                Err(err) => set_error_msg.set(Some(err)),
            }
            set_loading.set(false);
        });
    };

    let open_artist = move |id: String, title: String| {
        let tok = auth_token.get_untracked();
        set_view.set(ActiveView::Artist { title });
        set_artist_detail.set(None);
        set_results.set(Vec::new());
        set_loading.set(true);
        set_error_msg.set(None);
        spawn_local(async move {
            match api::fetch_artist(&id, &tok).await {
                Ok(detail) => {
                    set_results.set(detail.tracks.clone());
                    set_artist_detail.set(Some(detail));
                }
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
        if item.kind == "album" {
            open_album(item.id, item.name);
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
        seek_to(val);
    };

    let on_volume = move |e: ev::Event| {
        let val = event_target_value(&e).parse::<f64>().unwrap_or(0.85).clamp(0.0, 1.0);
        set_volume.set(val);
        if val > 0.01 {
            set_pre_mute_volume.set(val);
        }
    };

    let video_src = move || match media_plan.get() {
        Some(MediaSourcePlan::MuxedVideo { video_url, .. })
        | Some(MediaSourcePlan::SplitDash { video_url, .. }) => Some(video_url),
        _ => None,
    };

    let audio_src = move || match media_plan.get() {
        Some(MediaSourcePlan::AudioOnly { audio_url })
        | Some(MediaSourcePlan::SplitDash { audio_url, .. }) => Some(audio_url),
        _ => None,
    };

    let active_quality_badge = move || match media_plan.get() {
        Some(MediaSourcePlan::SplitDash { quality, .. }) => format!("{quality} DASH"),
        Some(MediaSourcePlan::MuxedVideo { quality, .. }) => quality,
        _ => String::new(),
    };

    view! {
        <div class="app-shell">
            <Show when=move || toast_msg.get().is_some()>
                <div class="toast">{move || toast_msg.get().unwrap_or_default()}</div>
            </Show>

            <aside class="nada-sidebar" aria-label="Sidebar">
                <button class="sb-brand" title="Beranda" on:click=move |_| set_view.set(ActiveView::Home)>
                    <span>"nada"</span><span class="sb-brand-dot">"."</span>
                </button>
                <div class="sb-nav">
                    <button
                        class=move || if matches!(view.get(), ActiveView::Home) { "sb-item is-active" } else { "sb-item" }
                        on:click=move |_| set_view.set(ActiveView::Home)
                    >
                        {icons::icon_home()}<span>{move || language.get().strings().nav_home}</span>
                    </button>
                    <button
                        class=move || if matches!(view.get(), ActiveView::Search) { "sb-item is-active" } else { "sb-item" }
                        on:click=move |_| set_view.set(ActiveView::Search)
                    >
                        {icons::icon_search()}<span>{move || language.get().strings().nav_search}</span>
                    </button>
                    <button
                        class=move || if matches!(view.get(), ActiveView::Library | ActiveView::LikedTracks | ActiveView::Playlist { .. }) { "sb-item is-active" } else { "sb-item" }
                        on:click=move |_| set_view.set(ActiveView::Library)
                    >
                        {icons::icon_library()}<span>{move || language.get().strings().nav_library}</span>
                    </button>
                    <button
                        class=move || if matches!(view.get(), ActiveView::Queue) { "sb-item is-active" } else { "sb-item" }
                        on:click=move |_| set_view.set(ActiveView::Queue)
                    >
                        {icons::icon_queue()}<span>{move || language.get().strings().nav_queue}</span>
                    </button>
                    <button
                        class=move || if matches!(view.get(), ActiveView::Lyrics) { "sb-item is-active" } else { "sb-item" }
                        on:click=move |_| {
                            set_view.set(ActiveView::Lyrics);
                            if let Some(tr) = queue_state.get_untracked().current_track().cloned() {
                                fetch_lyrics_for(tr);
                            }
                        }
                    >
                        {icons::icon_lyrics()}<span>{move || if language.get() == Language::En { "Lyrics" } else { "Lirik" }}</span>
                    </button>
                </div>
                <div class="sb-divider"></div>
                <div class="sb-pl-head">
                    <span>{move || language.get().strings().nav_playlists_header}</span>
                    <button
                        class="sb-pl-add"
                        title="Buat Playlist Baru"
                        on:click=move |_| {
                            set_create_seed_track.set(None);
                            set_new_pl_name.set(String::new());
                            set_new_pl_desc.set(String::new());
                            set_show_create_modal.set(true);
                        }
                    >
                        {icons::icon_plus()}
                    </button>
                </div>
                <div class="sb-pl-list">
                    {move || {
                        let pls = playlists.get();
                        if pls.is_empty() {
                            view! { <div class="sb-pl-empty">{move || if language.get() == Language::En { "No playlists yet." } else { "Belum ada playlist." }}</div> }.into_any()
                        } else {
                            pls.into_iter().map(|pl| {
                                let pid = pl.id.clone();
                                let pid_cls = pl.id.clone();
                                view! {
                                    <button
                                        class=move || if matches!(view.get(), ActiveView::Playlist { id } if id == pid_cls) { "sb-item is-active" } else { "sb-item" }
                                        on:click=move |_| set_view.set(ActiveView::Playlist { id: pid.clone() })
                                    >
                                        {icons::icon_queue()}
                                        <span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">{pl.name}</span>
                                    </button>
                                }
                            }).collect_view().into_any()
                        }
                    }}
                </div>
                <div class="sb-divider"></div>
                <div class="sb-footer">
                    <button
                        class=move || if matches!(view.get(), ActiveView::Profile) { "sb-item is-active" } else { "sb-item" }
                        on:click=move |_| {
                            set_profile_name_draft.set(profile_name.get_untracked());
                            set_view.set(ActiveView::Profile);
                        }
                    >
                        {icons::icon_user()}<span>{move || if language.get() == Language::En { "Profile" } else { "Profil" }}</span>
                    </button>
                    <button
                        class=move || if matches!(view.get(), ActiveView::Settings) { "sb-item is-active" } else { "sb-item" }
                        on:click=move |_| set_view.set(ActiveView::Settings)
                    >
                        {icons::icon_settings()}<span>{move || language.get().strings().nav_settings}</span>
                    </button>
                </div>
            </aside>

            <header class="topbar">
                <button class="brand" title="Beranda" on:click=move |_| set_view.set(ActiveView::Home)>
                    <img class="brand-logo" src="logo.png" alt="Nada" />
                </button>
                <button
                    class="btn btn-icon"
                    title="Kembali"
                    on:click=move |_| set_view.set(ActiveView::Home)
                >
                    "‹"
                </button>
                <form class="search-form" on:submit=on_search_submit>
                    <input
                        class="search-input"
                        type="search"
                        placeholder=move || language.get().strings().search_placeholder
                        prop:value=move || search_query.get()
                        on:input=move |e| set_search_query.set(event_target_value(&e))
                    />
                </form>
                <div class="topbar-tabs-capsule" role="tablist">
                    <button
                        class=move || if search_tab.get() == SearchTab::Tracks { "topbar-tab-btn is-active" } else { "topbar-tab-btn" }
                        on:click=move |_| { set_search_tab.set(SearchTab::Tracks); if !search_query.get_untracked().trim().is_empty() { set_view.set(ActiveView::Search); } }
                    >
                        {move || language.get().strings().tab_songs}
                    </button>
                    <button
                        class=move || if search_tab.get() == SearchTab::Videos { "topbar-tab-btn is-active" } else { "topbar-tab-btn" }
                        on:click=move |_| { set_search_tab.set(SearchTab::Videos); if !search_query.get_untracked().trim().is_empty() { set_view.set(ActiveView::Search); } }
                    >
                        {move || language.get().strings().tab_videos}
                    </button>
                    <button
                        class=move || if search_tab.get() == SearchTab::Albums { "topbar-tab-btn is-active" } else { "topbar-tab-btn" }
                        on:click=move |_| { set_search_tab.set(SearchTab::Albums); if !search_query.get_untracked().trim().is_empty() { set_view.set(ActiveView::Search); } }
                    >
                        {move || language.get().strings().tab_albums}
                    </button>
                    <button
                        class=move || if search_tab.get() == SearchTab::Artists { "topbar-tab-btn is-active" } else { "topbar-tab-btn" }
                        on:click=move |_| { set_search_tab.set(SearchTab::Artists); if !search_query.get_untracked().trim().is_empty() { set_view.set(ActiveView::Search); } }
                    >
                        {move || language.get().strings().tab_artists}
                    </button>
                </div>
                <button
                    class="btn btn-icon"
                    title="Bearer Token"
                    on:click=move |_| set_show_auth.update(|v| *v = !*v)
                >
                    {icons::icon_key()}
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
                            show_toast("Token tersimpan");
                            load_home();
                        }
                    >
                        "Simpan"
                    </button>
                </div>
            </Show>

            <nav class="nada-nav" aria-label="Navigasi utama">
                <button
                    class=move || if matches!(view.get(), ActiveView::Home) { "nada-nav-btn is-active" } else { "nada-nav-btn" }
                    on:click=move |_| set_view.set(ActiveView::Home)
                >
                    {icons::icon_home()}<span>{move || language.get().strings().nav_home}</span>
                </button>
                <button
                    class=move || if matches!(view.get(), ActiveView::Search) { "nada-nav-btn is-active" } else { "nada-nav-btn" }
                    on:click=move |_| set_view.set(ActiveView::Search)
                >
                    {icons::icon_search()}<span>{move || language.get().strings().nav_search}</span>
                </button>
                <button
                    class=move || if matches!(view.get(), ActiveView::Library | ActiveView::LikedTracks | ActiveView::Playlist { .. }) { "nada-nav-btn is-active" } else { "nada-nav-btn" }
                    on:click=move |_| set_view.set(ActiveView::Library)
                >
                    {icons::icon_library()}<span>{move || language.get().strings().nav_library}</span>
                </button>
                <button
                    class=move || if matches!(view.get(), ActiveView::Queue) { "nada-nav-btn is-active" } else { "nada-nav-btn" }
                    on:click=move |_| set_view.set(ActiveView::Queue)
                >
                    {icons::icon_queue()}<span>{move || language.get().strings().nav_queue}</span>
                </button>
                <button
                    class=move || if matches!(view.get(), ActiveView::Lyrics) { "nada-nav-btn is-active" } else { "nada-nav-btn" }
                    on:click=move |_| {
                        set_view.set(ActiveView::Lyrics);
                        if let Some(tr) = queue_state.get_untracked().current_track().cloned() {
                            fetch_lyrics_for(tr);
                        }
                    }
                >
                    {icons::icon_lyrics()}<span>{move || if language.get() == Language::En { "Lyrics" } else { "Lirik" }}</span>
                </button>
                <button
                    class=move || if matches!(view.get(), ActiveView::Profile) { "nada-nav-btn is-active" } else { "nada-nav-btn" }
                    on:click=move |_| {
                        set_profile_name_draft.set(profile_name.get_untracked());
                        set_view.set(ActiveView::Profile);
                    }
                >
                    {icons::icon_user()}<span>{move || if language.get() == Language::En { "Profile" } else { "Profil" }}</span>
                </button>
                <button
                    class=move || if matches!(view.get(), ActiveView::Settings) { "nada-nav-btn is-active" } else { "nada-nav-btn" }
                    on:click=move |_| set_view.set(ActiveView::Settings)
                >
                    {icons::icon_settings()}<span>{move || language.get().strings().nav_settings}</span>
                </button>
            </nav>

            <Show when=move || error_msg.get().is_some()>
                <div class="status-banner" role="alert">
                    <div class="status-banner-main">
                        <span class="status-banner-icon" aria-hidden="true">
                            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
                                <circle cx="12" cy="12" r="9"/>
                                <path d="M12 8v5"/>
                                <path d="M12 16h.01"/>
                            </svg>
                        </span>
                        <span class="status-banner-text">
                            {move || error_msg.get().unwrap_or_default()}
                        </span>
                    </div>
                    <div class="status-banner-actions">
                        <button
                            class="status-retry-btn"
                            on:click=move |_| {
                                set_error_msg.set(None);
                                load_home();
                            }
                        >
                            "Muat ulang"
                        </button>
                        <button
                            class="status-dismiss-btn"
                            title="Tutup"
                            aria-label="Tutup"
                            on:click=move |_| set_error_msg.set(None)
                        >
                            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
                                <path d="M18 6 6 18"/>
                                <path d="m6 6 12 12"/>
                            </svg>
                        </button>
                    </div>
                </div>
            </Show>

            <Show when=move || video_src().is_some()>
                {move || {
                    let cover = queue_state
                        .get()
                        .current_track()
                        .map(|t| api::cover_proxy_url(t.cover.as_deref()))
                        .unwrap_or_default();
                    view! {
                        <div class="video-ambient-backdrop" aria-hidden="true">
                            {if !cover.is_empty() {
                                Some(view! { <img class="video-ambient-img" src=cover alt="" /> })
                            } else {
                                None
                            }}
                            <div class="video-ambient-scrim"></div>
                        </div>
                    }
                }}
            </Show>

            <Show when=move || audio_src().is_some()>
                <audio
                    node_ref=audio_ref
                    src=move || audio_src().unwrap_or_default()
                    autoplay=true
                    on:playing=move |_| {
                        if !video_stalled.get_untracked() {
                            set_buffering.set(false);
                            set_is_playing.set(true);
                            if matches!(media_plan.get_untracked(), Some(MediaSourcePlan::SplitDash { .. })) {
                                if let Some(v) = video_ref.get() {
                                    let _ = v.play();
                                }
                            }
                        }
                    }
                    on:pause=move |_| {
                        if !video_stalled.get_untracked() {
                            set_is_playing.set(false);
                            if matches!(media_plan.get_untracked(), Some(MediaSourcePlan::SplitDash { .. })) {
                                if let Some(v) = video_ref.get() {
                                    let _ = v.pause();
                                }
                            }
                        }
                    }
                    on:waiting=move |_| {
                        set_buffering.set(true);
                        if matches!(media_plan.get_untracked(), Some(MediaSourcePlan::SplitDash { .. })) {
                            if let Some(v) = video_ref.get() {
                                if !v.paused() {
                                    let _ = v.pause();
                                }
                            }
                        }
                    }
                    on:timeupdate=move |_| {
                        if let Some(a) = audio_ref.get() {
                            let t = a.current_time();
                            if is_playing.get_untracked() {
                                let prev = last_listen_pos.get_untracked();
                                let dt = t - prev;
                                if dt > 0.0 && dt <= 2.5 {
                                    let add = dt.floor() as u64;
                                    if add > 0 {
                                        set_total_listen_secs.update(|s| *s = s.saturating_add(add));
                                        set_last_listen_pos.set(prev + add as f64);
                                    }
                                } else {
                                    set_last_listen_pos.set(t);
                                }
                            } else {
                                set_last_listen_pos.set(t);
                            }
                            set_current_time.set(t);
                            let d = a.duration();
                            if d.is_finite() { set_duration.set(d); }
                            // Drift correction for DASH Split Video + Audio (Audio-Master Sync)
                            if matches!(media_plan.get_untracked(), Some(MediaSourcePlan::SplitDash { .. })) {
                                if let Some(v) = video_ref.get() {
                                    if (v.current_time() - t).abs() > 0.30 {
                                        v.set_current_time(t);
                                    }
                                }
                            }
                        }
                    }
                    on:loadedmetadata=move |_| {
                        if let Some(a) = audio_ref.get() {
                            let d = a.duration();
                            if d.is_finite() && d > 0.0 {
                                set_duration.set(d);
                            }
                        }
                    }
                    on:canplay=move |_| {
                        if !video_stalled.get_untracked() {
                            set_buffering.set(false);
                        }
                    }
                    on:error=move |_| {
                        set_buffering.set(false);
                        set_is_playing.set(false);
                        set_error_msg.set(Some("Gagal memuat audio dari server — coba putar ulang atau ganti lagu.".to_string()));
                    }
                    on:ended=move |_| on_next(false)
                />
            </Show>

            {move || match view.get() {
                ActiveView::Home => view! {
                    <div>
                        <div class="home-hero">
                            <div class="home-hero-eyebrow">{move || if language.get() == Language::En { "EXPLORE" } else { "JELAJAH" }}</div>
                            <h1 class="home-hero-title">{move || if language.get() == Language::En { "What do you want to hear?" } else { "Mau dengerin apa?" }}</h1>
                        </div>
                        <For
                            each=move || shelves.get()
                            key=|s| (s.key, s.loading, s.items.len())
                            children=move |shelf| {
                                view! {
                                    <section class="shelf">
                                        <div class="shelf-header">
                                            <h2 class="shelf-title">{shelf.title}</h2>
                                            <span class="shelf-sub">{shelf.subtitle}</span>
                                        </div>
                                        {if shelf.loading && shelf.items.is_empty() {
                                            view! {
                                                <div class="card-grid">
                                                    {(0..8).map(|_| view! {
                                                        <div class="skeleton-card">
                                                            <div class="skeleton-box"/>
                                                            <div class="skeleton-line"/>
                                                            <div class="skeleton-line short"/>
                                                        </div>
                                                    }).collect_view()}
                                                </div>
                                            }.into_any()
                                        } else {
                                            view! {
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
                                            }.into_any()
                                        }}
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
                                    "Beranda"
                                </button>
                            </div>
                            <Show when=move || is_search>
                                <Show when=move || !recent_searches.get().is_empty()>
                                    <div class="recent-chips">
                                        <span class="recent-label">"Terakhir:"</span>
                                        {move || recent_searches.get().into_iter().map(|term| {
                                            let t_click = term.clone();
                                            view! {
                                                <button
                                                    class="chip-btn"
                                                    on:click=move |_| {
                                                        set_search_query.set(t_click.clone());
                                                        run_search();
                                                    }
                                                >
                                                    {term}
                                                </button>
                                            }
                                        }).collect_view()}
                                        <button
                                            class="chip-btn"
                                            on:click=move |_| set_recent_searches.set(Vec::new())
                                        >
                                            "Hapus"
                                        </button>
                                    </div>
                                </Show>
                                <div class="tabs">
                                    <button
                                        class=move || if search_tab.get() == SearchTab::Tracks { "btn btn-active" } else { "btn" }
                                        on:click=move |_| { set_search_tab.set(SearchTab::Tracks); run_search(); }
                                    >
                                        "Lagu"
                                    </button>
                                    <button
                                        class=move || if search_tab.get() == SearchTab::Videos { "btn btn-active" } else { "btn" }
                                        on:click=move |_| { set_search_tab.set(SearchTab::Videos); run_search(); }
                                    >
                                        "Video"
                                    </button>
                                    <button
                                        class=move || if search_tab.get() == SearchTab::Albums { "btn btn-active" } else { "btn" }
                                        on:click=move |_| { set_search_tab.set(SearchTab::Albums); run_search(); }
                                    >
                                        "Album"
                                    </button>
                                    <button
                                        class=move || if search_tab.get() == SearchTab::Artists { "btn btn-active" } else { "btn" }
                                        on:click=move |_| { set_search_tab.set(SearchTab::Artists); run_search(); }
                                    >
                                        "Artis"
                                    </button>
                                </div>
                            </Show>
                            {move || {
                                let show_albums = is_search && search_tab.get() == SearchTab::Albums;
                                let show_artists = is_search && search_tab.get() == SearchTab::Artists;
                                if show_albums {
                                    let list = album_results.get();
                                    view! {
                                        <div class="track-list">
                                            {list.into_iter().map(|album| {
                                                let cover = api::cover_proxy_url(album.cover.as_deref());
                                                let id = album.id.clone();
                                                let name = album.name.clone();
                                                let meta = match (album.artist.is_empty(), album.year) {
                                                    (false, Some(y)) => format!("{} • {} • {}", album.album_type, album.artist, y),
                                                    (false, None) => format!("{} • {}", album.album_type, album.artist),
                                                    (true, Some(y)) => format!("{} • {}", album.album_type, y),
                                                    (true, None) => album.album_type.clone(),
                                                };
                                                view! {
                                                    <button
                                                        class="track-row"
                                                        on:click=move |_| open_album(id.clone(), name.clone())
                                                    >
                                                        <img class="track-thumb" src=cover loading="lazy" alt=album.name.clone() />
                                                        <div class="track-meta">
                                                            <div class="card-name">{album.name}</div>
                                                            <div class="card-artist">{meta}</div>
                                                        </div>
                                                    </button>
                                                }
                                            }).collect_view()}
                                        </div>
                                    }.into_any()
                                } else if show_artists {
                                    let list = artist_results.get();
                                    view! {
                                        <div class="track-list">
                                            {list.into_iter().map(|artist| {
                                                let cover = api::cover_proxy_url(artist.avatar.as_deref());
                                                let id = artist.id.clone();
                                                let name = artist.name.clone();
                                                let sub = artist
                                                    .subscriber_count
                                                    .map(format_subscriber_count)
                                                    .unwrap_or_else(|| "Artis".to_string());
                                                view! {
                                                    <button
                                                        class="track-row"
                                                        on:click=move |_| open_artist(id.clone(), name.clone())
                                                    >
                                                        <img class="track-thumb artist-avatar" src=cover loading="lazy" alt=artist.name.clone() />
                                                        <div class="track-meta">
                                                            <div class="card-name">{artist.name}</div>
                                                            <div class="card-artist">{sub}</div>
                                                        </div>
                                                    </button>
                                                }
                                            }).collect_view()}
                                        </div>
                                    }.into_any()
                                } else {
                                    let all = results.get();
                                    let cur_id = queue_state.get().current_track().map(|t| t.id.clone());
                                    let liked_list = liked_tracks.get();
                                    view! {
                                        <div class="track-list">
                                            {all.iter().enumerate().map(|(idx, track)| {
                                                let cover = api::cover_proxy_url(track.cover.as_deref());
                                                let all_clone = all.clone();
                                                let active = cur_id.as_deref() == Some(track.id.as_str());
                                                let is_liked = liked_list.iter().any(|l| l.id == track.id);
                                                let dur_str = track.duration.map(|d| format_duration(d as f64)).unwrap_or_default();
                                                let t_like = track.clone();
                                                let t_queue = track.clone();
                                                let t_pl = track.clone();
                                                view! {
                                                    <div class="track-row-wrap">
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
                                                        <div class="track-actions">
                                                            <button
                                                                class=if is_liked { "icon-chip is-liked" } else { "icon-chip" }
                                                                title=if is_liked { "Hapus suka" } else { "Suka lagu" }
                                                                on:click=move |_| {
                                                                    let mut now_liked = false;
                                                                    set_liked_tracks.update(|list| {
                                                                        if let Some(pos) = list.iter().position(|x| x.id == t_like.id) {
                                                                            list.remove(pos);
                                                                        } else {
                                                                            list.insert(0, t_like.clone());
                                                                            now_liked = true;
                                                                        }
                                                                    });
                                                                    show_toast(if now_liked { "Ditambahkan ke Lagu Disukai" } else { "Dihapus dari Lagu Disukai" });
                                                                }
                                                            >
                                                                {icons::icon_heart(is_liked)}
                                                            </button>
                                                            <button
                                                                class="icon-chip"
                                                                title="Tambahkan ke antrean"
                                                                on:click=move |_| {
                                                                    let name = t_queue.name.clone();
                                                                    set_queue_state.update(|qs| {
                                                                        qs.queue.push(t_queue.clone());
                                                                        if qs.queue_index.is_none() {
                                                                            qs.queue_index = Some(0);
                                                                        }
                                                                    });
                                                                    show_toast(&format!("Ditambahkan ke antrean: {name}"));
                                                                }
                                                            >
                                                                {icons::icon_add_queue()}
                                                            </button>
                                                            <button
                                                                class="icon-chip"
                                                                title="Tambahkan ke playlist"
                                                                on:click=move |_| set_playlist_modal_track.set(Some(t_pl.clone()))
                                                            >
                                                                {icons::icon_add_playlist()}
                                                            </button>
                                                        </div>
                                                    </div>
                                                }
                                            }).collect_view()}
                                        </div>
                                    }.into_any()
                                }
                            }}
                        </div>
                    }.into_any()
                }
                ActiveView::Album { title } => {
                    view! {
                        <div>
                            <div class="shelf-header">
                                <h2 class="shelf-title">{title}</h2>
                                <button class="btn" on:click=move |_| set_view.set(ActiveView::Home)>
                                    "Beranda"
                                </button>
                            </div>
                            {move || album_detail.get().map(|album| {
                                let cover = api::cover_proxy_url(album.cover.as_deref());
                                let meta = match album.year {
                                    Some(y) => format!("{} • {} • {} lagu", album.album_type, y, album.tracks.len()),
                                    None => format!("{} • {} lagu", album.album_type, album.tracks.len()),
                                };
                                let tracks_for_play = album.tracks.clone();
                                let has_tracks = !tracks_for_play.is_empty();
                                let aid = album.artist_id.clone();
                                let aname = album.artist.clone();
                                view! {
                                    <div class="detail-hero">
                                        <img class="detail-cover" src=cover alt=album.name.clone() />
                                        <div class="detail-info">
                                            <h3 class="detail-title">{album.name}</h3>
                                            {if let Some(artist_id) = aid {
                                                let artist_label = aname.clone();
                                                view! {
                                                    <button
                                                        class="detail-artist-link"
                                                        on:click=move |_| open_artist(artist_id.clone(), artist_label.clone())
                                                    >
                                                        {aname}
                                                    </button>
                                                }.into_any()
                                            } else {
                                                view! { <div class="card-artist">{aname}</div> }.into_any()
                                            }}
                                            <div class="card-artist">{meta}</div>
                                            <Show when=move || has_tracks>
                                                <button
                                                    class="btn btn-accent"
                                                    on:click={
                                                        let tp = tracks_for_play.clone();
                                                        move |_| start_track_at(tp.clone(), 0)
                                                    }
                                                >
                                                    "Putar Semua"
                                                </button>
                                            </Show>
                                        </div>
                                    </div>
                                }
                            })}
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
                ActiveView::Artist { title } => {
                    view! {
                        <div>
                            <div class="shelf-header">
                                <h2 class="shelf-title">{title}</h2>
                                <button class="btn" on:click=move |_| set_view.set(ActiveView::Home)>
                                    "Beranda"
                                </button>
                            </div>
                            {move || artist_detail.get().map(|artist| {
                                let cover = api::cover_proxy_url(artist.header_image.as_deref());
                                let sub = artist
                                    .subscriber_count
                                    .map(format_subscriber_count)
                                    .unwrap_or_default();
                                let tracks_for_play = artist.tracks.clone();
                                let has_tracks = !tracks_for_play.is_empty();
                                let albums = artist.albums.clone();
                                let has_albums = !albums.is_empty();
                                let similar = artist.similar_artists.clone();
                                let has_similar = !similar.is_empty();
                                view! {
                                    <div>
                                        <div class="detail-hero">
                                            <img class="detail-cover artist-avatar" src=cover alt=artist.name.clone() />
                                            <div class="detail-info">
                                                <h3 class="detail-title">{artist.name}</h3>
                                                <div class="card-artist">{sub}</div>
                                                <Show when=move || has_tracks>
                                                    <button
                                                        class="btn btn-accent"
                                                        on:click={
                                                            let tp = tracks_for_play.clone();
                                                            move |_| start_track_at(tp.clone(), 0)
                                                        }
                                                    >
                                                        "Putar Populer"
                                                    </button>
                                                </Show>
                                            </div>
                                        </div>
                                        {artist.description.map(|d| view! { <p class="detail-desc">{d}</p> })}

                                        <Show when=move || !results.get().is_empty()>
                                            <h3 class="shelf-title" style="margin: 14px 0 8px;">"Lagu Populer"</h3>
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
                                        </Show>

                                        <Show when=move || has_albums>
                                            <h3 class="shelf-title" style="margin: 18px 0 8px;">"Album & Single"</h3>
                                            <div class="shelf-grid">
                                                {albums.iter().map(|al| {
                                                    let cover = api::cover_proxy_url(al.cover.as_deref());
                                                    let id = al.id.clone();
                                                    let name = al.name.clone();
                                                    let sub = match al.year {
                                                        Some(y) => format!("{} • {}", al.album_type, y),
                                                        None => al.album_type.clone(),
                                                    };
                                                    view! {
                                                        <button class="card" on:click=move |_| open_album(id.clone(), name.clone())>
                                                            <img class="card-cover" src=cover loading="lazy" alt=al.name.clone() />
                                                            <div class="card-name">{al.name.clone()}</div>
                                                            <div class="card-artist">{sub}</div>
                                                        </button>
                                                    }
                                                }).collect_view()}
                                            </div>
                                        </Show>

                                        <Show when=move || has_similar>
                                            <h3 class="shelf-title" style="margin: 18px 0 8px;">"Artis Serupa"</h3>
                                            <div class="shelf-grid">
                                                {similar.iter().map(|sim| {
                                                    let cover = api::cover_proxy_url(sim.avatar.as_deref());
                                                    let id = sim.id.clone();
                                                    let name = sim.name.clone();
                                                    view! {
                                                        <button class="card" on:click=move |_| open_artist(id.clone(), name.clone())>
                                                            <img class="card-cover artist-avatar" src=cover loading="lazy" alt=sim.name.clone() />
                                                            <div class="card-name">{sim.name.clone()}</div>
                                                        </button>
                                                    }
                                                }).collect_view()}
                                            </div>
                                        </Show>
                                    </div>
                                }
                            })}
                        </div>
                    }.into_any()
                }
                ActiveView::Library => {
                    view! {
                        <div>
                            <div class="shelf-header">
                                <h2 class="shelf-title">{move || if language.get() == Language::En { "Local Library" } else { "Pustaka Lokal" }}</h2>
                            </div>
                            <div class="settings-group">
                                <div class="settings-group-label">{move || if language.get() == Language::En { "CREATE NEW PLAYLIST" } else { "BUAT PLAYLIST BARU" }}</div>
                                <form
                                    style="display:flex;gap:8px;"
                                    on:submit=move |ev: ev::SubmitEvent| {
                                        ev.prevent_default();
                                        let name = new_pl_name.get_untracked().trim().to_string();
                                        let description = new_pl_desc.get_untracked().trim().to_string();
                                        if name.is_empty() { return; }
                                        let id = format!("pl_{}", js_sys::Date::now() as u64);
                                        set_playlists.update(|pls| pls.insert(0, storage::WebPlaylist { id, name: name.clone(), description, tracks: Vec::new() }));
                                        set_new_pl_name.set(String::new());
                                        set_new_pl_desc.set(String::new());
                                        show_toast(&format!("Playlist dibuat: {name}"));
                                    }
                                >
                                    <input
                                        class="search-input"
                                        placeholder="Nama playlist…"
                                        prop:value=move || new_pl_name.get()
                                        on:input=move |e| set_new_pl_name.set(event_target_value(&e))
                                    />
                                    <input
                                        class="search-input"
                                        placeholder="Deskripsi (opsional)"
                                        prop:value=move || new_pl_desc.get()
                                        on:input=move |e| set_new_pl_desc.set(event_target_value(&e))
                                    />
                                    <button class="btn btn-accent" type="submit">
                                        {icons::icon_plus()}<span>"Buat"</span>
                                    </button>
                                </form>
                            </div>
                            <div class="lib-grid">
                                <button class="lib-card" on:click=move |_| set_view.set(ActiveView::LikedTracks)>
                                    <span style="color:var(--glass-terracotta);">{icons::icon_heart(true)}</span>
                                    <strong>{move || if language.get() == Language::En { "Liked Songs" } else { "Lagu Disukai" }}</strong>
                                    <span class="settings-row-sub">{move || format!("{} lagu", liked_tracks.get().len())}</span>
                                </button>
                                {move || playlists.get().into_iter().map(|pl| {
                                    let pid = pl.id.clone();
                                    let cnt = pl.tracks.len();
                                    view! {
                                        <button class="lib-card" on:click=move |_| set_view.set(ActiveView::Playlist { id: pid.clone() })>
                                            <span style="color:var(--accent-gold);">{icons::icon_library()}</span>
                                            <strong>{pl.name}</strong>
                                            <span class="settings-row-sub">{format!("{cnt} lagu")}</span>
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        </div>
                    }.into_any()
                }
                ActiveView::LikedTracks => {
                    let tracks = liked_tracks.get();
                    view! {
                        <div>
                            <div class="shelf-header">
                                <h2 class="shelf-title">{move || if language.get() == Language::En { "Liked Songs" } else { "Lagu Disukai" }}</h2>
                                <button class="btn" on:click=move |_| set_view.set(ActiveView::Library)>"Kembali"</button>
                            </div>
                            {if tracks.is_empty() {
                                view! { <div class="queue-empty">{move || if language.get() == Language::En { "No liked songs yet." } else { "Belum ada lagu yang disukai." }}</div> }.into_any()
                            } else {
                                view! {
                                    <div class="track-list">
                                        {tracks.iter().enumerate().map(|(idx, t)| {
                                            let list_clone = tracks.clone();
                                            let cover = api::cover_proxy_url(t.cover.as_deref());
                                            let tid = t.id.clone();
                                            let dur_str = t.duration.map(|d| format_duration(d as f64)).unwrap_or_default();
                                            view! {
                                                <div class="track-row-wrap">
                                                    <button class="track-row" on:click=move |_| start_track_at(list_clone.clone(), idx)>
                                                        <img class="track-thumb" src=cover loading="lazy" alt=t.name.clone() />
                                                        <div class="track-meta">
                                                            <div class="card-name">{t.name.clone()}</div>
                                                            <div class="card-artist">{t.artist.clone()}</div>
                                                        </div>
                                                        <span class="track-dur">{dur_str}</span>
                                                    </button>
                                                    <button class="icon-chip is-liked" title="Hapus" on:click=move |_| {
                                                        set_liked_tracks.update(|l| l.retain(|x| x.id != tid));
                                                    }>
                                                        {icons::icon_trash()}
                                                    </button>
                                                </div>
                                            }
                                        }).collect_view()}
                                    </div>
                                }.into_any()
                            }}
                        </div>
                    }.into_any()
                }
                ActiveView::Playlist { id } => {
                    let pl_opt = playlists.get().into_iter().find(|p| p.id == id);
                    match pl_opt {
                        None => view! {
                            <div>
                                <p class="queue-empty">"Playlist tidak ditemukan."</p>
                                <button class="btn" on:click=move |_| set_view.set(ActiveView::Library)>"Pustaka"</button>
                            </div>
                        }.into_any(),
                        Some(pl) => {
                            let pl_id_del = pl.id.clone();
                            let pl_id_rm = pl.id.clone();
                            let tracks = pl.tracks.clone();
                            let all_play = tracks.clone();
                            let all_shuffle = tracks.clone();
                            let all_enqueue = tracks.clone();
                            let hero_cov = tracks
                                .iter()
                                .find_map(|t| t.cover.as_deref())
                                .map(|u| api::cover_proxy_url(Some(u)));
                            let total_secs: u64 = tracks.iter().filter_map(|t| t.duration.map(|d| d as u64)).sum();
                            let eyebrow = if total_secs >= 60 {
                                format!("PLAYLIST LOKAL · {} LAGU · {} MNT", tracks.len(), total_secs / 60)
                            } else {
                                format!("PLAYLIST LOKAL · {} LAGU", tracks.len())
                            };
                            let cur_id = queue_state.get().current_track().map(|t| t.id.clone());
                            view! {
                                <div>
                                    <div class="shelf-header" style="margin-bottom:10px;">
                                        <button class="btn" on:click=move |_| set_view.set(ActiveView::Library)>"← Kembali ke Pustaka"</button>
                                    </div>
                                    <section class="pl-hero">
                                        {hero_cov.clone().map(|u| view! { <img class="pl-hero-glow" src=u alt="" aria-hidden="true" /> })}
                                        {match hero_cov {
                                            Some(u) => view! { <img class="pl-hero-cover" src=u alt=pl.name.clone() /> }.into_any(),
                                            None => view! { <div class="pl-hero-cover">{icons::icon_library()}</div> }.into_any(),
                                        }}
                                        <div class="pl-hero-meta">
                                            <span class="pl-eyebrow">{eyebrow}</span>
                                            <h2 class="pl-hero-title">{pl.name}</h2>
                                            {(!pl.description.is_empty()).then(|| view! {
                                                <p class="settings-row-sub">{pl.description}</p>
                                            })}
                                            <div class="pl-hero-actions">
                                                <button class="btn btn-accent" disabled=tracks.is_empty() on:click=move |_| {
                                                    if !all_play.is_empty() { start_track_at(all_play.clone(), 0); }
                                                }>
                                                    {icons::icon_play()}<span>"Putar Semua"</span>
                                                </button>
                                                <button class="btn" disabled=tracks.is_empty() on:click=move |_| {
                                                    let mut list = all_shuffle.clone();
                                                    if !list.is_empty() {
                                                        let seed = js_sys::Date::now() as usize;
                                                        for i in (1..list.len()).rev() {
                                                            let j = (seed.wrapping_mul(i + 31) ^ i) % (i + 1);
                                                            list.swap(i, j);
                                                        }
                                                        start_track_at(list, 0);
                                                    }
                                                }>
                                                    {icons::icon_shuffle()}<span>"Acak"</span>
                                                </button>
                                                <button class="btn" disabled=tracks.is_empty() on:click=move |_| {
                                                    let cnt = all_enqueue.len();
                                                    set_queue_state.update(|qs| {
                                                        qs.queue.extend(all_enqueue.clone());
                                                        if qs.queue_index.is_none() && !qs.queue.is_empty() { qs.queue_index = Some(0); }
                                                    });
                                                    show_toast(&format!("{cnt} lagu ditambahkan ke antrean"));
                                                }>
                                                    {icons::icon_add_queue()}<span>"Tambah ke Antrean"</span>
                                                </button>
                                                <button class="btn" on:click=move |_| {
                                                    set_playlists.update(|pls| pls.retain(|p| p.id != pl_id_del));
                                                    set_view.set(ActiveView::Library);
                                                    show_toast("Playlist dihapus");
                                                }>
                                                    {icons::icon_trash()}<span>"Hapus"</span>
                                                </button>
                                            </div>
                                        </div>
                                    </section>
                                    {if tracks.is_empty() {
                                        view! { <div class="queue-empty">"Playlist ini masih kosong. Tambahkan lagu dari menu Cari."</div> }.into_any()
                                    } else {
                                        view! {
                                            <div class="queue-page-list">
                                                {tracks.iter().enumerate().map(|(idx, t)| {
                                                    let list_clone = tracks.clone();
                                                    let cover = api::cover_proxy_url(t.cover.as_deref());
                                                    let tid = t.id.clone();
                                                    let pid_rm = pl_id_rm.clone();
                                                    let active = cur_id.as_deref() == Some(t.id.as_str());
                                                    let dur_str = t.duration.map(|d| format_duration(d as f64)).unwrap_or_default();
                                                    view! {
                                                        <div class=if active { "queue-page-row playing" } else { "queue-page-row" }>
                                                            <span class="queue-num">{format!("{:02}", idx + 1)}</span>
                                                            <button class="queue-row-main" on:click=move |_| {
                                                                let qs = queue_state.get_untracked();
                                                                let all_synced = !list_clone.is_empty()
                                                                    && qs.queue.len() == list_clone.len()
                                                                    && list_clone.iter().all(|pt| qs.queue.iter().any(|qt| qt.id == pt.id));
                                                                if all_synced {
                                                                    if let Some(qi) = qs.queue.iter().position(|q| q.id == list_clone[idx].id) {
                                                                        play_index(qi);
                                                                        return;
                                                                    }
                                                                }
                                                                start_track_at(list_clone.clone(), idx);
                                                            }>
                                                                <img class="queue-thumb" src=cover loading="lazy" alt=t.name.clone() />
                                                                <div class="track-meta">
                                                                    <div class="queue-item-title">{t.name.clone()}</div>
                                                                    <div class="queue-item-artist">{t.artist.clone()}</div>
                                                                </div>
                                                            </button>
                                                            <span class="track-dur">{dur_str}</span>
                                                            <button class="icon-chip" title="Hapus dari playlist" on:click=move |_| {
                                                                set_playlists.update(|pls| {
                                                                    if let Some(p) = pls.iter_mut().find(|p| p.id == pid_rm) {
                                                                        p.tracks.retain(|x| x.id != tid);
                                                                    }
                                                                });
                                                            }>
                                                                {icons::icon_trash()}
                                                            </button>
                                                        </div>
                                                    }
                                                }).collect_view()}
                                            </div>
                                        }.into_any()
                                    }}
                                </div>
                            }.into_any()
                        }
                    }
                }
                ActiveView::Queue => {
                    view! {
                        <div>
                            <div class="shelf-header">
                                <div>
                                    <h2 class="shelf-title">{move || language.get().strings().queue_title}</h2>
                                    <div class="queue-count">{move || format!("{} lagu · seret untuk mengatur urutan", queue_state.get().queue.len())}</div>
                                </div>
                                <div style="display:flex;gap:8px;">
                                    <button class="btn" on:click=move |_| {
                                        set_pinned_ids.set(Vec::new());
                                        set_queue_state.update(|qs| {
                                            qs.queue.clear();
                                            qs.original_queue.clear();
                                            qs.queue_index = None;
                                        });
                                        show_toast("Antrean dibersihkan");
                                    }>
                                        "Bersihkan"
                                    </button>
                                </div>
                            </div>
                            {move || {
                                let qs = queue_state.get();
                                if qs.queue.is_empty() {
                                    view! { <div class="queue-empty">{move || language.get().strings().queue_empty}</div> }.into_any()
                                } else {
                                    view! {
                                        <div class="queue-page-list">
                                            {qs.queue.into_iter().enumerate().map(|(idx, t)| {
                                                let active = qs.queue_index == Some(idx);
                                                let cover = api::cover_proxy_url(t.cover.as_deref());
                                                let dur_str = t.duration.map(|d| format_duration(d as f64)).unwrap_or_default();
                                                let ctx_t = t.clone();
                                                view! {
                                                    <div
                                                        draggable="true"
                                                        class=move || {
                                                            let mut c = String::from("queue-page-row");
                                                            if active { c.push_str(" playing"); }
                                                            if dragging_idx.get() == Some(idx) { c.push_str(" is-dragging"); }
                                                            if drop_over_idx.get() == Some(idx) && dragging_idx.get() != Some(idx) { c.push_str(" is-drop-target"); }
                                                            c
                                                        }
                                                        on:dragstart=move |_| set_dragging_idx.set(Some(idx))
                                                        on:dragend=move |_| {
                                                            set_dragging_idx.set(None);
                                                            set_drop_over_idx.set(None);
                                                        }
                                                        on:dragover=move |ev: ev::DragEvent| {
                                                            ev.prevent_default();
                                                            set_drop_over_idx.set(Some(idx));
                                                        }
                                                        on:drop=move |ev: ev::DragEvent| {
                                                            ev.prevent_default();
                                                            if let Some(from) = dragging_idx.get_untracked() {
                                                                if from != idx {
                                                                    set_queue_state.update(|q| {
                                                                        if from < q.queue.len() && idx < q.queue.len() {
                                                                            let cur_id = q.queue_index.and_then(|i| q.queue.get(i)).map(|x| x.id.clone());
                                                                            let moved = q.queue.remove(from);
                                                                            q.queue.insert(idx, moved);
                                                                            if let Some(cid) = cur_id {
                                                                                q.queue_index = q.queue.iter().position(|x| x.id == cid);
                                                                            }
                                                                        }
                                                                    });
                                                                }
                                                            }
                                                            set_dragging_idx.set(None);
                                                            set_drop_over_idx.set(None);
                                                        }
                                                    >
                                                        <span class="queue-grip">{icons::icon_grip()}</span>
                                                        <span class="queue-num">{format!("{:02}", idx + 1)}</span>
                                                        <button
                                                            class="queue-row-main"
                                                            on:click=move |_| play_index(idx)
                                                            on:contextmenu=move |ev: ev::MouseEvent| {
                                                                ev.prevent_default();
                                                                let is_c = queue_state.get_untracked().queue_index == Some(idx);
                                                                set_context_menu.set(Some((ev.client_x() as f64, ev.client_y() as f64, ctx_t.clone(), is_c)));
                                                            }
                                                        >
                                                            <img class="queue-thumb" src=cover loading="lazy" alt=t.name.clone() />
                                                            <div class="track-meta">
                                                                <div class="queue-item-title">{t.name}</div>
                                                                <div class="queue-item-artist">{t.artist}</div>
                                                            </div>
                                                        </button>
                                                        <span class="track-dur">{dur_str}</span>
                                                        {
                                                            let pin_tid = t.id.clone();
                                                            let pin_tid_cls = t.id.clone();
                                                            view! {
                                                                <button
                                                                    class=move || {
                                                                        if pinned_ids.get().contains(&pin_tid_cls) {
                                                                            "icon-chip is-pinned"
                                                                        } else {
                                                                            "icon-chip"
                                                                        }
                                                                    }
                                                                    title=move || {
                                                                        if pinned_ids.get().contains(&pin_tid) {
                                                                            "Lepas sematan"
                                                                        } else {
                                                                            "Sematkan ke posisi pertama"
                                                                        }
                                                                    }
                                                                    on:click=move |_| {
                                                                        let tid_now = t.id.clone();
                                                                        let was_pinned = pinned_ids.get_untracked().contains(&tid_now);
                                                                        if was_pinned {
                                                                            set_pinned_ids.update(|p| p.retain(|x| x != &tid_now));
                                                                            show_toast("Sematan dilepas");
                                                                        } else {
                                                                            set_pinned_ids.update(|p| p.insert(0, tid_now.clone()));
                                                                            if idx > 0 {
                                                                                set_queue_state.update(|q| {
                                                                                    if idx < q.queue.len() {
                                                                                        let moved = q.queue.remove(idx);
                                                                                        q.queue.insert(0, moved);
                                                                                        if let Some(ci) = q.queue_index {
                                                                                            q.queue_index = Some(if ci == idx { 0 } else if ci < idx { ci + 1 } else { ci });
                                                                                        }
                                                                                    }
                                                                                });
                                                                            }
                                                                            show_toast("Lagu disematkan ke posisi pertama");
                                                                        }
                                                                    }
                                                                >
                                                                    {icons::icon_pin()}
                                                                </button>
                                                            }
                                                        }
                                                        <button class="icon-chip" title="Hapus" on:click=move |_| {
                                                            set_queue_state.update(|q| {
                                                                if idx < q.queue.len() {
                                                                    let removed = q.queue.remove(idx);
                                                                    set_pinned_ids.update(|p| p.retain(|x| x != &removed.id));
                                                                    if q.queue.is_empty() {
                                                                        q.queue_index = None;
                                                                    } else if let Some(ci) = q.queue_index {
                                                                        if ci == idx { q.queue_index = Some(ci.min(q.queue.len() - 1)); }
                                                                        else if ci > idx { q.queue_index = Some(ci - 1); }
                                                                    }
                                                                }
                                                            });
                                                        }>
                                                            {icons::icon_trash()}
                                                        </button>
                                                    </div>
                                                }
                                            }).collect_view()}
                                        </div>
                                    }.into_any()
                                }
                            }}
                        </div>
                    }.into_any()
                }
                ActiveView::Settings => {
                    view! {
                        <div>
                            <div class="shelf-header">
                                <h2 class="shelf-title">{move || language.get().strings().settings_title}</h2>
                            </div>
                            <div class="settings-group">
                                <div class="settings-group-label">{move || language.get().strings().settings_group_audio}</div>
                                <div>
                                    <div class="settings-row-title">"Kualitas Video Bawaan"</div>
                                    <div class="settings-row-sub">"Resolusi stream video untuk pemutaran web (otomatis atau tetap)."</div>
                                    <div class="seg-pills">
                                        {[
                                            (VideoQualityPref::Auto, "Auto"),
                                            (VideoQualityPref::P1080, "1080p"),
                                            (VideoQualityPref::P720, "720p"),
                                            (VideoQualityPref::P480, "480p"),
                                            (VideoQualityPref::P360, "360p"),
                                        ].into_iter().map(|(q, lbl)| {
                                            view! {
                                                <button
                                                    class=move || if video_quality.get() == q { "seg-pill is-active" } else { "seg-pill" }
                                                    on:click=move |_| {
                                                        set_video_quality.set(q);
                                                        show_toast(&format!("Kualitas video: {lbl}"));
                                                    }
                                                >
                                                    {lbl}
                                                </button>
                                            }
                                        }).collect_view()}
                                    </div>
                                </div>
                                <div class="settings-row" style="margin-top:10px;">
                                    <div>
                                        <div class="settings-row-title">"Putar otomatis (Autoplay)"</div>
                                        <div class="settings-row-sub">"Lanjutkan ke rekomendasi radio saat antrean habis."</div>
                                    </div>
                                    <button
                                        type="button"
                                        role="switch"
                                        class=move || if queue_state.get().autoplay { "toggle-switch is-on" } else { "toggle-switch" }
                                        on:click=move |_| {
                                            set_queue_state.update(|q| q.autoplay = !q.autoplay);
                                        }
                                    >
                                        <span class="toggle-knob"></span>
                                    </button>
                                </div>
                                <div class="settings-row">
                                    <div>
                                        <div class="settings-row-title">"Mode Video"</div>
                                        <div class="settings-row-sub">"Tampilkan panggung video saat tersedia."</div>
                                    </div>
                                    <button
                                        type="button"
                                        role="switch"
                                        class=move || if want_video.get() { "toggle-switch is-on" } else { "toggle-switch" }
                                        on:click=move |_| set_want_video.update(|v| *v = !*v)
                                    >
                                        <span class="toggle-knob"></span>
                                    </button>
                                </div>
                            </div>
                            <div class="settings-group">
                                <div class="settings-group-label">"AUTENTIKASI SERVER"</div>
                                <div class="settings-row">
                                    <input
                                        class="search-input"
                                        type="password"
                                        placeholder="NADA_AUTH_TOKEN (opsional)"
                                        prop:value=move || auth_token.get()
                                        on:input=move |e| set_auth_token.set(event_target_value(&e))
                                    />
                                    <button class="btn btn-accent" on:click=move |_| {
                                        api::save_auth_token(&auth_token.get_untracked());
                                        show_toast("Token tersimpan");
                                    }>
                                        "Simpan"
                                    </button>
                                </div>
                            </div>
                            <div class="settings-group">
                                <div class="settings-group-label">{move || language.get().strings().settings_group_system}</div>
                                <div class="settings-row">
                                    <div>
                                        <div class="settings-row-title">{move || language.get().strings().settings_language_title}</div>
                                        <div class="settings-row-sub">{move || language.get().strings().settings_language_sub}</div>
                                    </div>
                                </div>
                                <div class="seg-pills" style="margin-top:8px;">
                                    {Language::ALL.into_iter().map(|lang| {
                                        view! {
                                            <button
                                                class=move || if language.get() == lang { "seg-pill is-active" } else { "seg-pill" }
                                                on:click=move |_| {
                                                    set_language.set(lang);
                                                    show_toast(&format!("{}: {}", lang.strings().settings_language_title, lang.full_label()));
                                                }
                                            >
                                                {lang.full_label()}
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            </div>
                            <div class="settings-group">
                                <div class="settings-group-label">{move || if language.get() == Language::En { "ABOUT" } else { "TENTANG" }}</div>
                                <div class="settings-row-title">"Nada Web-UI v0.4.1"</div>
                                <div class="settings-row-sub">"100% Rust WASM (Leptos) · iLaras v2.0 + Glisse Liquid Glass"</div>
                            </div>
                        </div>
                    }.into_any()
                }
                ActiveView::Lyrics => {
                    let is_en = language.get() == Language::En;
                    view! {
                        <div class="lyrics-page">
                            <div class="lyrics-hero">
                                {move || {
                                    if let Some(tr) = queue_state.get().current_track().cloned() {
                                        let cover = api::cover_proxy_url(tr.cover.as_deref());
                                        view! {
                                            <img class="lyrics-cover" src=cover alt=tr.name.clone() />
                                            <div class="lyrics-hero-meta">
                                                <div class="pl-eyebrow">
                                                    {move || lyrics_data.get().map(|d| d.source).unwrap_or(if is_en { "LYRICS" } else { "LIRIK" })}
                                                </div>
                                                <h2 class="pl-hero-title">{tr.name}</h2>
                                                <div class="card-artist">{tr.artist}</div>
                                            </div>
                                        }.into_any()
                                    } else {
                                        view! {
                                            <div class="lyrics-hero-meta">
                                                <div class="pl-eyebrow">{if is_en { "LYRICS" } else { "LIRIK" }}</div>
                                                <h2 class="pl-hero-title">{if is_en { "No track playing" } else { "Belum ada lagu diputar" }}</h2>
                                                <div class="card-artist">{if is_en { "Play a song to view synced lyrics." } else { "Putar lagu untuk melihat lirik tersinkron." }}</div>
                                            </div>
                                        }.into_any()
                                    }
                                }}
                            </div>
                            <div class="lyrics-body">
                                {move || {
                                    if lyrics_loading.get() {
                                        return view! { <div class="queue-empty">{if is_en { "Fetching lyrics from LRCLIB…" } else { "Mengambil lirik dari LRCLIB…" }}</div> }.into_any();
                                    }
                                    if let Some(err) = lyrics_error.get() {
                                        return view! { <div class="queue-empty">{err}</div> }.into_any();
                                    }
                                    match lyrics_data.get() {
                                        Some(data) if !data.lines.is_empty() => {
                                            let pos = current_time.get();
                                            let active_idx = if data.synced {
                                                api::active_lyric_index(&data.lines, pos)
                                            } else {
                                                None
                                            };
                                            data.lines.into_iter().enumerate().map(|(idx, line)| {
                                                let is_active = active_idx == Some(idx);
                                                let ts = line.time_secs;
                                                view! {
                                                    <button
                                                        type="button"
                                                        class=if is_active { "lyric-line is-active" } else { "lyric-line" }
                                                        disabled=ts.is_none()
                                                        on:click=move |_| {
                                                            if let Some(sec) = ts {
                                                                seek_to(sec);
                                                            }
                                                        }
                                                    >
                                                        {if line.text.is_empty() { "♪".to_string() } else { line.text }}
                                                    </button>
                                                }
                                            }).collect_view().into_any()
                                        }
                                        _ => view! {
                                            <div class="queue-empty">{if is_en { "Lyrics not found for this track." } else { "Lirik tidak ditemukan untuk lagu ini." }}</div>
                                        }.into_any(),
                                    }
                                }}
                            </div>
                        </div>
                    }.into_any()
                }
                ActiveView::Profile => {
                    let is_en = language.get() == Language::En;
                    view! {
                        <div class="profile-page">
                            <div class="profile-hero">
                                <div class="profile-avatar">
                                    {move || storage::profile_initials(&profile_name.get())}
                                </div>
                                <div class="profile-meta">
                                    <div class="pl-eyebrow">{if is_en { "LOCAL PROFILE" } else { "PROFIL LOKAL" }}</div>
                                    <h2 class="pl-hero-title">
                                        {move || {
                                            let n = profile_name.get();
                                            if n.trim().is_empty() { "Pendengar Nada".to_string() } else { n }
                                        }}
                                    </h2>
                                    <div class="profile-edit-row">
                                        <input
                                            class="search-input"
                                            style="max-width:260px;"
                                            placeholder=if is_en { "Display name…" } else { "Nama tampilan…" }
                                            prop:value=move || profile_name_draft.get()
                                            on:input=move |e| set_profile_name_draft.set(event_target_value(&e))
                                        />
                                        <button
                                            class="btn btn-accent"
                                            on:click=move |_| {
                                                let clean = profile_name_draft.get_untracked().trim().to_string();
                                                set_profile_name.set(clean);
                                                show_toast(if is_en { "Profile saved" } else { "Profil tersimpan" });
                                            }
                                        >
                                            {if is_en { "Save" } else { "Simpan" }}
                                        </button>
                                    </div>
                                </div>
                            </div>

                            <div class="profile-stats-grid">
                                <div class="stat-card">
                                    <div class="stat-value">{move || total_plays.get().to_string()}</div>
                                    <div class="stat-label">{if is_en { "Total Plays" } else { "Total Putar" }}</div>
                                </div>
                                <div class="stat-card">
                                    <div class="stat-value">{move || storage::format_listen_duration(total_listen_secs.get())}</div>
                                    <div class="stat-label">{if is_en { "Listen Time" } else { "Waktu Dengar" }}</div>
                                </div>
                                <div class="stat-card">
                                    <div class="stat-value">{move || liked_tracks.get().len().to_string()}</div>
                                    <div class="stat-label">{if is_en { "Liked Tracks" } else { "Lagu Disukai" }}</div>
                                </div>
                                <div class="stat-card">
                                    <div class="stat-value">{move || playlists.get().len().to_string()}</div>
                                    <div class="stat-label">{if is_en { "Local Playlists" } else { "Playlist Lokal" }}</div>
                                </div>
                            </div>

                            <div class="settings-group">
                                <div class="settings-group-label">{if is_en { "MUSIC TASTE" } else { "SELERA MUSIK" }}</div>
                                <div class="taste-chips">
                                    {storage::ONBOARDING_TASTES.into_iter().map(|genre| {
                                        let g = genre.to_string();
                                        let g_clk = g.clone();
                                        view! {
                                            <button
                                                type="button"
                                                class=move || if taste_genres.get().contains(&g) { "taste-chip is-selected" } else { "taste-chip" }
                                                on:click=move |_| {
                                                    set_taste_genres.update(|list| {
                                                        if let Some(pos) = list.iter().position(|x| x == &g_clk) {
                                                            list.remove(pos);
                                                        } else {
                                                            list.push(g_clk.clone());
                                                        }
                                                    });
                                                }
                                            >
                                                {genre}
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            </div>

                            <div class="settings-group">
                                <div class="settings-group-label">{if is_en { "TOP ARTISTS" } else { "ARTIS TERATAS" }}</div>
                                {move || {
                                    let mut items: Vec<(String, u32)> = artist_plays.get().into_iter().collect();
                                    items.sort_by(|a, b| b.1.cmp(&a.1));
                                    items.truncate(5);
                                    if items.is_empty() {
                                        view! { <div class="settings-row-sub">{if is_en { "No listening history yet." } else { "Belum ada riwayat putar." }}</div> }.into_any()
                                    } else {
                                        items.into_iter().map(|(artist, count)| {
                                            view! {
                                                <div class="top-artist-row">
                                                    <span>{artist}</span>
                                                    <span class="top-artist-count">{format!("{count}x")}</span>
                                                </div>
                                            }
                                        }).collect_view().into_any()
                                    }
                                }}
                            </div>

                            <div class="settings-group">
                                <div class="settings-group-label">{if is_en { "BACKUP & RESTORE" } else { "CADANGAN & PULIHKAN" }}</div>
                                <div style="display:flex;flex-wrap:wrap;gap:10px;margin-top:6px;">
                                    <button
                                        class="btn btn-accent"
                                        on:click=move |_| {
                                            let qs = queue_state.get_untracked();
                                            let prefs = storage::WebPrefs {
                                                volume: volume.get_untracked(),
                                                repeat: qs.repeat,
                                                shuffle: qs.shuffle,
                                                autoplay: qs.autoplay,
                                                want_video: want_video.get_untracked(),
                                                video_quality: video_quality.get_untracked(),
                                                language: language.get_untracked(),
                                                queue: qs.queue,
                                                original_queue: qs.original_queue,
                                                queue_index: qs.queue_index,
                                                liked_tracks: liked_tracks.get_untracked(),
                                                playlists: playlists.get_untracked(),
                                                recent_searches: recent_searches.get_untracked(),
                                                onboarding_done: onboarding_done.get_untracked(),
                                                profile_name: profile_name.get_untracked(),
                                                taste_genres: taste_genres.get_untracked(),
                                                total_listen_secs: total_listen_secs.get_untracked(),
                                                total_plays: total_plays.get_untracked(),
                                                artist_plays: artist_plays.get_untracked(),
                                            };
                                            if let Ok(json) = serde_json::to_string_pretty(&prefs) {
                                                set_backup_json_text.set(json);
                                                set_backup_modal_open.set(true);
                                            }
                                        }
                                    >
                                        {icons::icon_download()}
                                        <span>{if is_en { "Export / Import JSON" } else { "Ekspor / Impor JSON" }}</span>
                                    </button>
                                    <button
                                        class="btn"
                                        on:click=move |_| set_onboarding_done.set(false)
                                    >
                                        {if is_en { "Open Onboarding" } else { "Buka Onboarding" }}
                                    </button>
                                </div>
                            </div>
                        </div>
                    }.into_any()
                }
            }}

            <Show when=move || backup_modal_open.get()>
                <div class="modal-backdrop" on:click=move |_| set_backup_modal_open.set(false)>
                    <div class="modal-card" style="max-width:520px;" on:click=|ev: ev::MouseEvent| ev.stop_propagation()>
                        <div class="modal-header">
                            <h3 class="modal-title">{move || if language.get() == Language::En { "Local Backup JSON" } else { "Cadangan Lokal JSON" }}</h3>
                            <button class="modal-close" aria-label="Tutup" on:click=move |_| set_backup_modal_open.set(false)>{icons::icon_close()}</button>
                        </div>
                        <textarea
                            class="backup-textarea"
                            prop:value=move || backup_json_text.get()
                            on:input=move |e| set_backup_json_text.set(event_target_value(&e))
                        ></textarea>
                        <div style="display:flex;justify-content:flex-end;gap:8px;margin-top:12px;">
                            <button class="btn" on:click=move |_| set_backup_modal_open.set(false)>
                                {move || if language.get() == Language::En { "Close" } else { "Tutup" }}
                            </button>
                            <button
                                class="btn btn-accent"
                                on:click=move |_| {
                                    let raw = backup_json_text.get_untracked();
                                    if raw.len() > 2 * 1024 * 1024 {
                                        show_toast("Ukuran JSON backup melebihi batas 2 MB");
                                        return;
                                    }
                                    match serde_json::from_str::<storage::WebPrefs>(&raw) {
                                        Ok(mut p) => {
                                            if !p.volume.is_finite() { p.volume = 0.85; } else { p.volume = p.volume.clamp(0.0, 1.0); }
                                            p.profile_name = p.profile_name.trim().chars().take(48).collect();
                                            p.recent_searches.truncate(20);
                                            set_volume.set(p.volume);
                                            set_want_video.set(p.want_video);
                                            set_video_quality.set(p.video_quality);
                                            set_language.set(p.language);
                                            set_liked_tracks.set(p.liked_tracks.clone());
                                            set_playlists.set(p.playlists.clone());
                                            set_recent_searches.set(p.recent_searches.clone());
                                            set_profile_name.set(p.profile_name.clone());
                                            set_profile_name_draft.set(p.profile_name.clone());
                                            set_taste_genres.set(p.taste_genres.clone());
                                            set_total_listen_secs.set(p.total_listen_secs);
                                            set_total_plays.set(p.total_plays);
                                            set_artist_plays.set(p.artist_plays.clone());
                                            if p.onboarding_done {
                                                set_onboarding_done.set(true);
                                            }
                                            set_queue_state.set(p.into_queue_state());
                                            set_backup_modal_open.set(false);
                                            show_toast("Backup berhasil dipulihkan");
                                        }
                                        Err(_) => show_toast("JSON backup tidak valid"),
                                    }
                                }
                            >
                                {icons::icon_upload()}
                                <span>{move || if language.get() == Language::En { "Restore Backup" } else { "Pulihkan Backup" }}</span>
                            </button>
                        </div>
                    </div>
                </div>
            </Show>

            <Show when=move || !onboarding_done.get()>
                <div class="modal-backdrop">
                    <div class="modal-card onboarding-card" style="max-width:480px;">
                        <div class="pl-eyebrow">"NADA 2.0"</div>
                        <h2 class="modal-title" style="font-size:1.5rem;margin:6px 0 8px;">
                            {move || if language.get() == Language::En { "Welcome to Nada" } else { "Selamat Datang di Nada" }}
                        </h2>
                        <div class="settings-row-sub" style="margin-bottom:14px;">
                            {move || if language.get() == Language::En { "Pure local-first music & video player. No account required." } else { "Pemutar musik & video lokal tanpa login. Semua tersimpan di perangkatmu." }}
                        </div>
                        <label class="modal-field-label">{move || if language.get() == Language::En { "Your Name (optional)" } else { "Nama Tampilan (opsional)" }}</label>
                        <input
                            class="search-input"
                            style="width:100%;"
                            placeholder=move || if language.get() == Language::En { "Example: Anand" } else { "Contoh: Anand" }
                            prop:value=move || profile_name_draft.get()
                            on:input=move |e| set_profile_name_draft.set(event_target_value(&e))
                        />
                        <label class="modal-field-label" style="margin-top:12px;">{move || if language.get() == Language::En { "Pick your music taste" } else { "Pilih selera musikmu" }}</label>
                        <div class="taste-chips" style="margin-bottom:16px;">
                            {storage::ONBOARDING_TASTES.into_iter().map(|genre| {
                                let g = genre.to_string();
                                let g_clk = g.clone();
                                view! {
                                    <button
                                        type="button"
                                        class=move || if taste_genres.get().contains(&g) { "taste-chip is-selected" } else { "taste-chip" }
                                        on:click=move |_| {
                                            set_taste_genres.update(|list| {
                                                if let Some(pos) = list.iter().position(|x| x == &g_clk) {
                                                    list.remove(pos);
                                                } else {
                                                    list.push(g_clk.clone());
                                                }
                                            });
                                        }
                                    >
                                        {genre}
                                    </button>
                                }
                            }).collect_view()}
                        </div>
                        <button
                            class="modal-cta-jade"
                            on:click=move |_| {
                                let clean = profile_name_draft.get_untracked().trim().to_string();
                                if !clean.is_empty() {
                                    set_profile_name.set(clean);
                                }
                                set_onboarding_done.set(true);
                                show_toast("Selamat mendengarkan!");
                            }
                        >
                            {move || if language.get() == Language::En { "Start Listening" } else { "Mulai Mendengarkan" }}
                        </button>
                        <button
                            class="btn"
                            style="width:100%;margin-top:8px;justify-content:center;"
                            on:click=move |_| set_onboarding_done.set(true)
                        >
                            {move || if language.get() == Language::En { "Skip for now" } else { "Lewati" }}
                        </button>
                    </div>
                </div>
            </Show>

            <Show when=move || context_menu.get().is_some()>
                <div class="ctx-backdrop" on:click=move |_| set_context_menu.set(None) on:contextmenu=move |ev: ev::MouseEvent| { ev.prevent_default(); set_context_menu.set(None); }>
                    {move || context_menu.get().map(|(x, y, tr, is_curr)| {
                        let is_liked = liked_tracks.get().iter().any(|t| t.id == tr.id);
                        let tr_play = tr.clone();
                        let tr_next = tr.clone();
                        let tr_q = tr.clone();
                        let tr_like = tr.clone();
                        let tr_pl = tr.clone();
                        let tr_lyr = tr.clone();
                        let (win_w, win_h) = web_sys::window()
                            .map(|w| {
                                (
                                    w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1280.0),
                                    w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(720.0),
                                )
                            })
                            .unwrap_or((1280.0, 720.0));
                        let cx = x.clamp(12.0, (win_w - 224.0).max(12.0));
                        let cy = y.clamp(12.0, (win_h - 270.0).max(12.0));
                        let style = format!("left:{cx}px;top:{cy}px;");
                        let ctx_s = language.get().strings();
                        view! {
                            <div class="ctx-menu" style=style on:click=|ev: ev::MouseEvent| ev.stop_propagation()>
                                {(!is_curr).then(|| view! {
                                    <button class="ctx-item" on:click=move |_| {
                                        let id = tr_play.id.clone();
                                        let pos = queue_state.get_untracked().queue.iter().position(|t| t.id == id);
                                        if let Some(i) = pos {
                                            play_index(i);
                                        } else {
                                            set_queue_state.update(|q| q.set_queue(vec![tr_play.clone()], 0));
                                            resolve_and_play(tr_play.clone());
                                        }
                                        set_context_menu.set(None);
                                    }>
                                        {icons::icon_play()}<span>{ctx_s.ctx_play_now}</span>
                                    </button>
                                })}
                                <button class="ctx-item" on:click=move |_| {
                                    set_queue_state.update(|q| {
                                        let pos = q.queue_index.map(|i| (i + 1).min(q.queue.len())).unwrap_or(0);
                                        q.queue.insert(pos, tr_next.clone());
                                        q.original_queue.push(tr_next.clone());
                                    });
                                    show_toast(ctx_s.ctx_play_next);
                                    set_context_menu.set(None);
                                }>
                                    {icons::icon_next()}<span>{ctx_s.ctx_play_next}</span>
                                </button>
                                <button class="ctx-item" on:click=move |_| {
                                    set_queue_state.update(|q| {
                                        q.queue.push(tr_q.clone());
                                        q.original_queue.push(tr_q.clone());
                                    });
                                    show_toast(ctx_s.ctx_add_queue);
                                    set_context_menu.set(None);
                                }>
                                    {icons::icon_add_queue()}<span>{ctx_s.ctx_add_queue}</span>
                                </button>
                                <button class="ctx-item" on:click=move |_| {
                                    let tid = tr_like.id.clone();
                                    set_liked_tracks.update(|list| {
                                        if let Some(p) = list.iter().position(|x| x.id == tid) {
                                            list.remove(p);
                                        } else {
                                            list.insert(0, tr_like.clone());
                                        }
                                    });
                                    set_context_menu.set(None);
                                }>
                                    {icons::icon_heart(is_liked)}
                                    <span>{if is_liked { ctx_s.ctx_liked_remove } else { ctx_s.ctx_like }}</span>
                                </button>
                                <button class="ctx-item" on:click=move |_| {
                                    set_playlist_modal_track.set(Some(tr_pl.clone()));
                                    set_context_menu.set(None);
                                }>
                                    {icons::icon_add_playlist()}<span>{ctx_s.ctx_add_playlist}</span>
                                </button>
                                <button class="ctx-item" on:click=move |_| {
                                    set_view.set(ActiveView::Lyrics);
                                    fetch_lyrics_for(tr_lyr.clone());
                                    set_context_menu.set(None);
                                }>
                                    {icons::icon_lyrics()}<span>{if language.get() == Language::En { "View lyrics" } else { "Lihat lirik" }}</span>
                                </button>
                            </div>
                        }
                    })}
                </div>
            </Show>

            <Show when=move || playlist_modal_track.get().is_some()>
                <div class="modal-backdrop" on:click=move |_| {
                    set_playlist_modal_track.set(None);
                    set_add_pl_query.set(String::new());
                }>
                    <div class="modal-card" on:click=|ev: ev::MouseEvent| ev.stop_propagation()>
                        <div class="modal-header">
                            <h3 class="modal-title">{move || language.get().strings().modal_add_pl_title}</h3>
                            <button
                                class="modal-close"
                                aria-label="Tutup"
                                on:click=move |_| {
                                    set_playlist_modal_track.set(None);
                                    set_add_pl_query.set(String::new());
                                }
                            >
                                "×"
                            </button>
                        </div>
                        {move || playlist_modal_track.get().map(|tr| {
                            let cover = api::cover_proxy_url(tr.cover.as_deref());
                            let in_count = playlists.get().iter().filter(|p| p.tracks.iter().any(|x| x.id == tr.id)).count();
                            view! {
                                <div class="modal-track-strip">
                                    <img class="modal-track-thumb" src=cover alt=tr.name.clone() />
                                    <div class="modal-track-meta">
                                        <div class="modal-track-title">{tr.name}</div>
                                        <div class="modal-track-artist">{tr.artist}</div>
                                    </div>
                                    {(in_count > 0).then(|| view! {
                                        <span class="modal-chip-jade">{format!("Di {in_count} playlist")}</span>
                                    })}
                                </div>
                            }
                        })}
                        <Show when=move || { playlists.get().len() > 4 }>
                            <input
                                class="search-input"
                                style="width:100%;margin-bottom:12px;"
                                placeholder="Cari playlist..."
                                prop:value=move || add_pl_query.get()
                                on:input=move |e| set_add_pl_query.set(event_target_value(&e))
                            />
                        </Show>
                        <div class="modal-section-row">
                            <span class="modal-section-label">"PLAYLIST LOKAL"</span>
                            <span class="modal-section-count">
                                {move || format!("{} playlist", playlists.get().len())}
                            </span>
                        </div>
                        <div class="modal-list">
                            {move || {
                                let target_track = playlist_modal_track.get();
                                let pls = playlists.get();
                                let q = add_pl_query.get().trim().to_lowercase();
                                if pls.is_empty() {
                                    return view! {
                                        <div class="queue-empty">"Belum ada playlist lokal. Buat playlist baru di bawah."</div>
                                    }.into_any();
                                }
                                let filtered: Vec<_> = pls
                                    .into_iter()
                                    .filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q))
                                    .collect();
                                if filtered.is_empty() {
                                    return view! {
                                        <div class="queue-empty">"Tidak ada playlist yang cocok"</div>
                                    }.into_any();
                                }
                                let tid_opt = target_track.as_ref().map(|t| t.id.clone());
                                filtered.into_iter().map(|pl| {
                                    let pid = pl.id.clone();
                                    let pname = pl.name.clone();
                                    let already_in = tid_opt.as_deref().is_some_and(|tid| pl.tracks.iter().any(|x| x.id == tid));
                                    let pl_cov = pl.tracks.iter().find_map(|x| x.cover.as_deref()).map(|u| api::cover_proxy_url(Some(u)));
                                    view! {
                                        <button
                                            class=if already_in { "modal-pl-row is-selected" } else { "modal-pl-row" }
                                            on:click=move |_| {
                                                if let Some(t) = playlist_modal_track.get_untracked() {
                                                    if already_in {
                                                        set_playlists.update(|list| {
                                                            if let Some(p) = list.iter_mut().find(|p| p.id == pid) {
                                                                p.tracks.retain(|x| x.id != t.id);
                                                            }
                                                        });
                                                        show_toast(&format!("Dihapus dari {pname}"));
                                                    } else {
                                                        set_playlists.update(|list| {
                                                            if let Some(p) = list.iter_mut().find(|p| p.id == pid) {
                                                                if !p.tracks.iter().any(|x| x.id == t.id) {
                                                                    p.tracks.push(t);
                                                                }
                                                            }
                                                        });
                                                        show_toast(&format!("Ditambahkan ke {pname}"));
                                                    }
                                                }
                                            }
                                        >
                                            {match pl_cov {
                                                Some(u) => view! { <img class="modal-pl-cover" src=u loading="lazy" alt=pl.name.clone() /> }.into_any(),
                                                None => view! { <div class="modal-pl-cover">{icons::icon_library()}</div> }.into_any(),
                                            }}
                                            <div class="modal-track-meta">
                                                <div class="modal-track-title">{pl.name}</div>
                                                <div class="modal-track-artist">{format!("{} lagu", pl.tracks.len())}</div>
                                            </div>
                                            <span class="modal-toggle-circle">
                                                {if already_in {
                                                    icons::icon_check().into_any()
                                                } else {
                                                    icons::icon_plus().into_any()
                                                }}
                                            </span>
                                        </button>
                                    }
                                }).collect_view().into_any()
                            }}
                        </div>
                        <div class="modal-divider"></div>
                        <button
                            class="modal-cta-jade"
                            on:click=move |_| {
                                set_create_seed_track.set(playlist_modal_track.get_untracked());
                                set_new_pl_name.set(String::new());
                                set_new_pl_desc.set(String::new());
                                set_playlist_modal_track.set(None);
                                set_add_pl_query.set(String::new());
                                set_show_create_modal.set(true);
                            }
                        >
                            {move || language.get().strings().modal_new_pl_cta}
                        </button>
                    </div>
                </div>
            </Show>

            <Show when=move || show_create_modal.get()>
                <div class="modal-backdrop" on:click=move |_| {
                    set_show_create_modal.set(false);
                    set_create_seed_track.set(None);
                }>
                    <div class="modal-card" style="max-width:460px;" on:click=|ev: ev::MouseEvent| ev.stop_propagation()>
                        <div class="modal-header">
                            <div>
                                <div class="pl-eyebrow">"PUSTAKA NADA"</div>
                                <h3 class="modal-title">{move || language.get().strings().modal_create_pl_title}</h3>
                            </div>
                            <button
                                class="modal-close"
                                aria-label="Tutup"
                                on:click=move |_| {
                                    set_show_create_modal.set(false);
                                    set_create_seed_track.set(None);
                                }
                            >
                                "×"
                            </button>
                        </div>
                        <form on:submit=move |ev: ev::SubmitEvent| {
                            ev.prevent_default();
                            let name = new_pl_name.get_untracked().trim().to_string();
                            if name.is_empty() {
                                show_toast("Nama playlist tidak boleh kosong");
                                return;
                            }
                            let desc = new_pl_desc.get_untracked().trim().to_string();
                            let seeds = create_seed_track.get_untracked().into_iter().collect::<Vec<_>>();
                            let id = format!("pl_{}", js_sys::Date::now() as u64);
                            set_playlists.update(|pls| {
                                pls.insert(0, storage::WebPlaylist { id: id.clone(), name: name.clone(), description: desc, tracks: seeds });
                            });
                            set_new_pl_name.set(String::new());
                            set_new_pl_desc.set(String::new());
                            set_create_seed_track.set(None);
                            set_show_create_modal.set(false);
                            show_toast(&format!("Playlist dibuat: {name}"));
                        }>
                            <label class="modal-field-label">"Nama Playlist"</label>
                            <input
                                class="search-input"
                                style="width:100%;"
                                placeholder="Contoh: Senja di Jakarta"
                                prop:value=move || new_pl_name.get()
                                on:input=move |e| set_new_pl_name.set(event_target_value(&e))
                            />
                            <label class="modal-field-label" style="color:var(--text-muted);font-weight:400;">"Deskripsi (opsional)"</label>
                            <input
                                class="search-input"
                                style="width:100%;"
                                placeholder="Suasana atau tema playlist…"
                                prop:value=move || new_pl_desc.get()
                                on:input=move |e| set_new_pl_desc.set(event_target_value(&e))
                            />
                            <div class="modal-divider"></div>
                            <button class="modal-cta-brass" type="submit">{move || language.get().strings().modal_create_pl_cta}</button>
                        </form>
                    </div>
                </div>
            </Show>

            <Show when=move || queue_open.get()>
                <div class="queue-backdrop" on:click=move |_| set_queue_open.set(false)></div>
                <aside class="queue-drawer" aria-label="Antrean">
                    <div class="queue-header">
                        <div>
                            <h3 class="queue-title">"Antrean"</h3>
                            <div class="queue-count">
                                {move || format!("{} lagu", queue_state.get().queue.len())}
                            </div>
                        </div>
                        <button
                            class="queue-close"
                            title="Tutup"
                            aria-label="Tutup antrean"
                            on:click=move |_| set_queue_open.set(false)
                        >
                            "×"
                        </button>
                    </div>
                    <div class="queue-list">
                        {move || {
                            let qs = queue_state.get();
                            if qs.queue.is_empty() {
                                view! {
                                    <div class="queue-empty">"Antrean masih kosong"</div>
                                }.into_any()
                            } else {
                                qs.queue.into_iter().enumerate().map(|(idx, track)| {
                                    let active = qs.queue_index == Some(idx);
                                    let cover = api::cover_proxy_url(track.cover.as_deref());
                                    view! {
                                        <button
                                            class=if active { "queue-item playing" } else { "queue-item" }
                                            on:click=move |_| play_index(idx)
                                        >
                                            <img class="queue-thumb" src=cover loading="lazy" alt=track.name.clone() />
                                            <div class="track-meta">
                                                <div class="queue-item-title">{track.name}</div>
                                                <div class="queue-item-artist">{track.artist}</div>
                                            </div>
                                        </button>
                                    }
                                }).collect_view().into_any()
                            }
                        }}
                    </div>
                    <div class="queue-footer">
                        <div class="queue-autoplay-info">
                            <div class="queue-autoplay-label">"Autoplay"</div>
                            <div class="queue-autoplay-sub">
                                {move || {
                                    if queue_state.get().repeat != RepeatMode::Off {
                                        "Nonaktif saat mode Repeat aktif"
                                    } else {
                                        "Putar lagu berikutnya otomatis"
                                    }
                                }}
                            </div>
                        </div>
                        <button
                            type="button"
                            role="switch"
                            aria-checked=move || {
                                let qs = queue_state.get();
                                if qs.autoplay && qs.repeat == RepeatMode::Off { "true" } else { "false" }
                            }
                            disabled=move || queue_state.get().repeat != RepeatMode::Off
                            class=move || {
                                let qs = queue_state.get();
                                if qs.repeat != RepeatMode::Off {
                                    "toggle-switch is-disabled"
                                } else if qs.autoplay {
                                    "toggle-switch is-on"
                                } else {
                                    "toggle-switch"
                                }
                            }
                            on:click=move |_| {
                                if queue_state.get_untracked().repeat != RepeatMode::Off {
                                    return;
                                }
                                let mut next = false;
                                set_queue_state.update(|q| {
                                    q.autoplay = !q.autoplay;
                                    next = q.autoplay;
                                });
                                show_toast(if next { "Autoplay aktif" } else { "Autoplay mati" });
                            }
                        >
                            <span class="toggle-knob"></span>
                        </button>
                    </div>
                </aside>
            </Show>

            <div class="bottom-dock-stack">
                <Show when=move || video_src().is_some()>
                    <div class="video-stage">
                        <div class="video-overlay-top-left">
                            <span class="video-quality-pill">{active_quality_badge}</span>
                            <div class="video-quality-menu">
                                {VideoQualityPref::ALL.into_iter().map(|q| {
                                    view! {
                                        <button
                                            class=move || if video_quality.get() == q { "quality-chip active" } else { "quality-chip" }
                                            on:click=move |_| apply_quality(q)
                                        >
                                            {q.label()}
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        </div>
                        <div class="video-overlay-top-right">
                            <button
                                class="video-icon-btn"
                                title="Picture-in-Picture"
                                on:click=move |_| {
                                    if let Some(v) = video_ref.get() {
                                        if !browser::request_video_pip(&v) {
                                            show_toast("PiP tidak didukung browser ini");
                                        }
                                    }
                                }
                            >
                                {icons::icon_pip()}
                            </button>
                            <button
                                class="video-icon-btn"
                                title="Fullscreen (F)"
                                on:click=move |_| {
                                    if let Some(v) = video_ref.get() {
                                        let _ = browser::request_video_fullscreen(&v);
                                    }
                                }
                            >
                                {icons::icon_fullscreen()}
                            </button>
                        </div>
                        <Show when=move || buffering.get()>
                            <div class="video-buffering-overlay" role="status" aria-label="Memuat video">
                                <span class="video-spinner" aria-hidden="true"></span>
                            </div>
                        </Show>
                        <video
                            node_ref=video_ref
                            src=move || video_src().unwrap_or_default()
                            autoplay=true
                            playsinline=true
                            muted=move || matches!(media_plan.get(), Some(MediaSourcePlan::SplitDash { .. }))
                            on:playing=move |_| {
                                set_buffering.set(false);
                                set_is_playing.set(true);
                                if video_stalled.get_untracked()
                                    && matches!(media_plan.get_untracked(), Some(MediaSourcePlan::SplitDash { .. }))
                                {
                                    set_video_stalled.set(false);
                                    if let Some(a) = audio_ref.get() {
                                        if let Some(v) = video_ref.get() {
                                            a.set_current_time(v.current_time());
                                        }
                                        let _ = a.play();
                                    }
                                }
                            }
                            on:canplay=move |_| {
                                if video_stalled.get_untracked()
                                    && matches!(media_plan.get_untracked(), Some(MediaSourcePlan::SplitDash { .. }))
                                {
                                    set_video_stalled.set(false);
                                    set_buffering.set(false);
                                    if let Some(a) = audio_ref.get() {
                                        if let Some(v) = video_ref.get() {
                                            a.set_current_time(v.current_time());
                                        }
                                        let _ = a.play();
                                    }
                                }
                            }
                            on:waiting=move |_| {
                                set_buffering.set(true);
                                if matches!(media_plan.get_untracked(), Some(MediaSourcePlan::SplitDash { .. })) {
                                    set_video_stalled.set(true);
                                    if let Some(a) = audio_ref.get() {
                                        if !a.paused() {
                                            let _ = a.pause();
                                        }
                                    }
                                }
                            }
                            on:loadedmetadata=move |_| {
                                if matches!(media_plan.get_untracked(), Some(MediaSourcePlan::MuxedVideo { .. })) {
                                    if let Some(el) = video_ref.get() {
                                        let d = el.duration();
                                        if d.is_finite() && d > 0.0 {
                                            set_duration.set(d);
                                        }
                                    }
                                }
                            }
                            on:timeupdate=move |_| {
                                if matches!(media_plan.get_untracked(), Some(MediaSourcePlan::MuxedVideo { .. })) {
                                    if let Some(el) = video_ref.get() {
                                        let t = el.current_time();
                                        if is_playing.get_untracked() {
                                            let prev = last_listen_pos.get_untracked();
                                            let dt = t - prev;
                                            if dt > 0.0 && dt <= 2.5 {
                                                let add = dt.floor() as u64;
                                                if add > 0 {
                                                    set_total_listen_secs.update(|s| *s = s.saturating_add(add));
                                                    set_last_listen_pos.set(prev + add as f64);
                                                }
                                            } else {
                                                set_last_listen_pos.set(t);
                                            }
                                        } else {
                                            set_last_listen_pos.set(t);
                                        }
                                        set_current_time.set(t);
                                        let d = el.duration();
                                        if d.is_finite() { set_duration.set(d); }
                                    }
                                }
                            }
                            on:error=move |_| {
                                if let Some(MediaSourcePlan::SplitDash { audio_url, .. }) = media_plan.get_untracked() {
                                    set_video_stalled.set(false);
                                    set_buffering.set(false);
                                    set_media_plan.set(Some(MediaSourcePlan::AudioOnly { audio_url }));
                                    if let Some(a) = audio_ref.get() {
                                        let _ = a.play();
                                    }
                                    show_toast("Video gagal dimuat, beralih ke mode Audio");
                                } else {
                                    set_buffering.set(false);
                                    set_is_playing.set(false);
                                    set_error_msg.set(Some("Gagal memuat video dari server.".to_string()));
                                }
                            }
                            on:ended=move |_| {
                                if matches!(media_plan.get_untracked(), Some(MediaSourcePlan::MuxedVideo { .. })) {
                                    on_next(false);
                                }
                            }
                        />
                    </div>
                </Show>

                <footer class="player-dock">
                <div class="dock-grid">
                    <div class="dock-now">
                        {move || {
                            if let Some(t) = queue_state.get().current_track().cloned() {
                                let cover = api::cover_proxy_url(t.cover.as_deref());
                                view! {
                                    <div class=move || if buffering.get() { "dock-now-loaded is-buffering" } else { "dock-now-loaded" }>
                                        <img class="track-thumb" src=cover alt=t.name.clone() />
                                        <div class="track-meta">
                                            <div class="card-name">{t.name}</div>
                                            <div class="card-artist">
                                                {move || if buffering.get() {
                                                    if language.get() == Language::En { "Loading…" } else { "Memuat…" }
                                                } else {
                                                    ""
                                                }}
                                                {move || if buffering.get() { String::new() } else { t.artist.clone() }}
                                            </div>
                                        </div>
                                    </div>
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

                    <div class="dock-center">
                        <div class="dock-controls">
                            <button
                                class=move || if queue_state.get().shuffle { "btn btn-icon btn-active" } else { "btn btn-icon" }
                                title="Shuffle (S)"
                                on:click=move |_| {
                                    let seed = (js_sys::Date::now() as u64) ^ 0x517c_c1b7_2722_0a95;
                                    let mut active = false;
                                    set_queue_state.update(|q| {
                                        q.toggle_shuffle(seed);
                                        active = q.shuffle;
                                    });
                                    show_toast(if active { "Shuffle aktif" } else { "Shuffle mati" });
                                }
                            >
                                {icons::icon_shuffle()}
                            </button>
                            <button class="btn btn-icon" title="Sebelumnya" on:click=move |_| on_prev()>
                                {icons::icon_prev()}
                            </button>
                            <button
                                class=move || if buffering.get() { "btn btn-play btn-accent is-loading" } else { "btn btn-play btn-accent" }
                                title="Play / Pause (Space)"
                                on:click=move |_| set_playback(!is_playing.get_untracked())
                            >
                                {move || if is_playing.get() { icons::icon_pause().into_any() } else { icons::icon_play().into_any() }}
                            </button>
                            <button class="btn btn-icon" title="Berikutnya" on:click=move |_| on_next(true)>
                                {icons::icon_next()}
                            </button>
                            <button
                                class=move || if queue_state.get().repeat != RepeatMode::Off { "btn btn-icon btn-active" } else { "btn btn-icon" }
                                title="Repeat (R)"
                                on:click=move |_| {
                                    let mut next_mode = RepeatMode::Off;
                                    set_queue_state.update(|q| {
                                        q.repeat = q.repeat.next();
                                        next_mode = q.repeat;
                                    });
                                    let label = match next_mode {
                                        RepeatMode::Off => "Repeat: Mati",
                                        RepeatMode::All => "Repeat: Semua",
                                        RepeatMode::One => "Repeat: Satu",
                                    };
                                    show_toast(label);
                                }
                            >
                                {icons::icon_repeat()}
                                <Show when=move || queue_state.get().repeat == RepeatMode::One>
                                    <span class="repeat-badge">"1"</span>
                                </Show>
                            </button>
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
                        </div>
                    </div>

                    <div class="dock-right">
                        <button
                            class=move || if want_video.get() { "btn btn-active" } else { "btn" }
                            title="Toggle mode Video"
                            on:click=move |_| {
                                let next = !want_video.get_untracked();
                                set_want_video.set(next);
                                show_toast(if next { "Mode Video aktif" } else { "Mode Audio aktif" });
                                if let Some(streams) = active_streams.get_untracked() {
                                    let resume_at = current_time.get_untracked();
                                    if let Some(plan) = pick_media_plan(&streams, next, video_quality.get_untracked()) {
                                        set_media_plan.set(Some(plan));
                                        if resume_at > 0.5 {
                                            if let Some(win) = web_sys::window() {
                                                let cb = Closure::once(move || seek_to(resume_at));
                                                let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                                                    cb.as_ref().unchecked_ref(),
                                                    250,
                                                );
                                                cb.forget();
                                            }
                                        }
                                    }
                                }
                            }
                        >
                            {icons::icon_video()}
                            <span>{move || if want_video.get() { "Video" } else { "Audio" }}</span>
                        </button>
                        <div class="volume-box">
                            <button
                                class="btn btn-icon"
                                title="Mute / Unmute (M)"
                                on:click=move |_| {
                                    let cur = volume.get_untracked();
                                    if cur > 0.001 {
                                        set_pre_mute_volume.set(cur);
                                        set_volume.set(0.0);
                                    } else {
                                        set_volume.set(pre_mute_volume.get_untracked().max(0.2));
                                    }
                                }
                            >
                                {move || icons::icon_volume(volume.get() <= 0.001)}
                            </button>
                            <input
                                class="volume-slider"
                                type="range"
                                min="0"
                                max="1"
                                step="0.02"
                                prop:value=move || volume.get().to_string()
                                on:input=on_volume
                            />
                        </div>
                        <button
                            class=move || if matches!(view.get(), ActiveView::Lyrics) { "btn btn-icon btn-active" } else { "btn btn-icon" }
                            title="Lirik"
                            on:click=move |_| {
                                if matches!(view.get_untracked(), ActiveView::Lyrics) {
                                    set_view.set(ActiveView::Home);
                                } else {
                                    set_view.set(ActiveView::Lyrics);
                                    if let Some(tr) = queue_state.get_untracked().current_track().cloned() {
                                        fetch_lyrics_for(tr);
                                    }
                                }
                            }
                        >
                            {icons::icon_lyrics()}
                        </button>
                        <button
                            class=move || if queue_open.get() { "btn btn-icon btn-active" } else { "btn btn-icon" }
                            title="Antrean"
                            on:click=move |_| set_queue_open.update(|v| *v = !*v)
                        >
                            {icons::icon_queue()}
                        </button>
                    </div>
                </div>
            </footer>
            </div>
        </div>
    }
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}
