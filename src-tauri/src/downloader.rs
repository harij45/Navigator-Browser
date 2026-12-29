use crate::downloads::{
    decode_data_url, effective_download_dir, ensure_filename_extension,
    filename_from_content_disposition, guess_filename_from_url, sanitize_download_filename,
    unique_destination_path, DownloadItem, DownloadState,
};
use crate::state::AppState;
use crate::{
    default_safari_ua, emit_downloads_state, schedule_download_toast_auto_hide,
    show_download_toast_if_enabled,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tauri::AppHandle;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use url::Url;

enum StreamOutcome {
    Completed(u64),
    Paused(u64),
    Canceled(u64),
    Failed(u64, String),
}

fn part_path_for(dest_path: &Path) -> PathBuf {
    let mut os = dest_path.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

async fn stream_single_response_buffered(
    mut resp: reqwest::Response,
    part_path: &Path,
    id: &str,
    total_bytes: Option<u64>,
    resume_offset: u64,
    cancel_flag: &std::sync::atomic::AtomicBool,
    pause_flag: &std::sync::atomic::AtomicBool,
    app: &AppHandle,
    state: &Arc<AppState>,
) -> StreamOutcome {
    let mut raw_file = if resume_offset > 0 {
        match tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .open(part_path)
            .await
        {
            Ok(f) => f,
            Err(e) => return StreamOutcome::Failed(resume_offset, format!("Could not open partial file: {e}")),
        }
    } else {
        match tokio::fs::File::create(part_path).await {
            Ok(f) => f,
            Err(e) => return StreamOutcome::Failed(0, format!("Could not create file: {e}")),
        }
    };
    if resume_offset > 0 {
        if let Err(e) = raw_file.seek(std::io::SeekFrom::Start(resume_offset)).await {
            return StreamOutcome::Failed(resume_offset, format!("Could not seek partial file: {e}"));
        }
    }
    let mut writer = tokio::io::BufWriter::with_capacity(512 * 1024, raw_file);

    let started_at = std::time::Instant::now();
    let mut last_emit = std::time::Instant::now();
    let mut last_sample = std::time::Instant::now();
    let mut bytes_since_sample: u64 = 0;
    let mut ema_speed: f64 = 0.0;
    let mut downloaded: u64 = resume_offset;

    loop {
        if cancel_flag.load(Ordering::SeqCst) {
            return StreamOutcome::Canceled(downloaded);
        }
        if pause_flag.load(Ordering::SeqCst) {
            let _ = writer.flush().await;
            return StreamOutcome::Paused(downloaded);
        }

        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if let Err(err) = writer.write_all(&chunk).await {
                    return StreamOutcome::Failed(downloaded, format!("Write error: {err}"));
                }
                let chunk_len = chunk.len() as u64;
                downloaded = downloaded.saturating_add(chunk_len);
                bytes_since_sample = bytes_since_sample.saturating_add(chunk_len);

                let sample_dt = last_sample.elapsed().as_secs_f64();
                if sample_dt >= 0.35 {
                    let inst_speed = bytes_since_sample as f64 / sample_dt;
                    ema_speed = if ema_speed <= 0.0 {
                        inst_speed
                    } else {
                        ema_speed * 0.6 + inst_speed * 0.4
                    };
                    last_sample = std::time::Instant::now();
                    bytes_since_sample = 0;
                }

                if last_emit.elapsed() >= std::time::Duration::from_millis(120) {
                    let elapsed = started_at.elapsed().as_secs_f64().max(0.1);
                    let speed = if ema_speed > 0.0 {
                        ema_speed
                    } else {
                        downloaded.saturating_sub(resume_offset) as f64 / elapsed
                    };
                    let eta = total_bytes.and_then(|tot| {
                        if tot > downloaded && speed > 1.0 {
                            Some(((tot - downloaded) as f64 / speed).ceil() as u64)
                        } else {
                            None
                        }
                    });
                    state.downloads.update_progress(
                        id,
                        downloaded,
                        total_bytes,
                        speed,
                        eta,
                        None,
                    );
                    emit_downloads_state(app, state);
                    last_emit = std::time::Instant::now();
                }
            }
            Ok(None) => break,
            Err(err) => {
                return StreamOutcome::Failed(downloaded, format!("Network error: {err}"));
            }
        }
    }

    if let Err(e) = writer.flush().await {
        return StreamOutcome::Failed(downloaded, format!("Flush error: {e}"));
    }
    StreamOutcome::Completed(downloaded)
}

#[cfg(unix)]
async fn write_all_at_blocking(
    file: Arc<std::fs::File>,
    data: Vec<u8>,
    offset: u64,
) -> Result<(), String> {
    use std::os::unix::fs::FileExt;
    tokio::task::spawn_blocking(move || file.write_all_at(&data, offset))
        .await
        .map_err(|e| format!("Write task failed: {e}"))?
        .map_err(|e| format!("Write error: {e}"))
}

#[cfg(unix)]
async fn stream_range_slice(
    mut resp: reqwest::Response,
    file: Arc<std::fs::File>,
    range_start: u64,
    range_end_inclusive: u64,
    shared_downloaded: Arc<AtomicU64>,
    cancel_flag: Arc<std::sync::atomic::AtomicBool>,
    pause_flag: Arc<std::sync::atomic::AtomicBool>,
) -> Result<(), String> {
    const FLUSH_THRESHOLD: usize = 256 * 1024;
    let max_bytes = range_end_inclusive - range_start + 1;
    let mut written_in_slice: u64 = 0;
    let mut write_offset: u64 = range_start;
    let mut buf: Vec<u8> = Vec::with_capacity(FLUSH_THRESHOLD + 64 * 1024);

    loop {
        if cancel_flag.load(Ordering::SeqCst) {
            return Err("Canceled".to_string());
        }
        if pause_flag.load(Ordering::SeqCst) {
            return Err("Paused".to_string());
        }
        if written_in_slice + (buf.len() as u64) >= max_bytes {
            break;
        }
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                let remaining = (max_bytes - (written_in_slice + buf.len() as u64)) as usize;
                let take = chunk.len().min(remaining);
                if take == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..take]);
                shared_downloaded.fetch_add(take as u64, Ordering::Relaxed);
                if buf.len() >= FLUSH_THRESHOLD {
                    let flush_buf =
                        std::mem::replace(&mut buf, Vec::with_capacity(FLUSH_THRESHOLD + 64 * 1024));
                    let flush_len = flush_buf.len() as u64;
                    write_all_at_blocking(file.clone(), flush_buf, write_offset).await?;
                    write_offset += flush_len;
                    written_in_slice += flush_len;
                }
            }
            Ok(None) => break,
            Err(err) => return Err(format!("Network error: {err}")),
        }
    }

    if !buf.is_empty() {
        write_all_at_blocking(file, buf, write_offset).await?;
    }
    Ok(())
}

#[cfg(unix)]
async fn download_parallel_4way(
    mut resp0: reqwest::Response,
    url: &Url,
    ua: &str,
    referer: Option<&str>,
    cookie_header: Option<&str>,
    part_path: &Path,
    id: &str,
    total: u64,
    cancel_flag: Arc<std::sync::atomic::AtomicBool>,
    pause_flag: Arc<std::sync::atomic::AtomicBool>,
    app: &AppHandle,
    state: &Arc<AppState>,
) -> StreamOutcome {
    const FLUSH_THRESHOLD: usize = 256 * 1024;
    let part = total / 4;
    let std_file = match std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(part_path)
    {
        Ok(f) => f,
        Err(e) => return StreamOutcome::Failed(0, format!("Could not create file: {e}")),
    };
    if let Err(e) = std_file.set_len(total) {
        return StreamOutcome::Failed(0, format!("Could not preallocate file: {e}"));
    }
    let file = Arc::new(std_file);
    let shared_downloaded = Arc::new(AtomicU64::new(0));

    let (workers_tx, mut workers_rx) =
        tokio::sync::oneshot::channel::<Option<Vec<tokio::task::JoinHandle<Result<(), String>>>>>();

    let coord_client = state.download_client.clone();
    let coord_url = url.clone();
    let coord_ua = ua.to_string();
    let coord_ref = referer.map(|s| s.to_string());
    let coord_cookie = cookie_header.map(|s| s.to_string());
    let coord_file = file.clone();
    let coord_dl = shared_downloaded.clone();
    let coord_cancel = cancel_flag.clone();
    let coord_pause = pause_flag.clone();

    let coord_handle = tokio::spawn(async move {
        let ranges = [
            (part, part * 2 - 1),
            (part * 2, part * 3 - 1),
            (part * 3, total - 1),
        ];
        let mut req_futs = Vec::with_capacity(3);
        for (start, end) in ranges {
            let mut req = coord_client
                .get(coord_url.clone())
                .header("User-Agent", &coord_ua)
                .header("Accept", "*/*")
                .header("Range", format!("bytes={start}-{end}"));
            if let Some(ref_url) = coord_ref.as_deref() {
                if ref_url.starts_with("http://") || ref_url.starts_with("https://") {
                    req = req.header("Referer", ref_url);
                }
            }
            if let Some(cookie) = coord_cookie.as_deref() {
                if !cookie.is_empty() {
                    req = req.header("Cookie", cookie);
                }
            }
            req_futs.push(async move {
                let r = req.send().await.ok()?;
                if r.status() == reqwest::StatusCode::PARTIAL_CONTENT {
                    Some((start, end, r))
                } else {
                    None
                }
            });
        }
        let mut iter = req_futs.into_iter();
        let (f1, f2, f3) = (iter.next().unwrap(), iter.next().unwrap(), iter.next().unwrap());
        let (r1, r2, r3) = tokio::join!(f1, f2, f3);
        match (r1, r2, r3) {
            (Some(s1), Some(s2), Some(s3))
                if !coord_cancel.load(Ordering::SeqCst) && !coord_pause.load(Ordering::SeqCst) =>
            {
                let handles = [s1, s2, s3]
                    .into_iter()
                    .map(|(s, e, r)| {
                        tokio::spawn(stream_range_slice(
                            r,
                            coord_file.clone(),
                            s,
                            e,
                            coord_dl.clone(),
                            coord_cancel.clone(),
                            coord_pause.clone(),
                        ))
                    })
                    .collect();
                let _ = workers_tx.send(Some(handles));
            }
            _ => {
                let _ = workers_tx.send(None);
            }
        }
    });

    let rep_dl = shared_downloaded.clone();
    let rep_cancel = cancel_flag.clone();
    let rep_pause = pause_flag.clone();
    let rep_app = app.clone();
    let rep_state = state.clone();
    let rep_id = id.to_string();
    let rep_handle = tokio::spawn(async move {
        let started_at = std::time::Instant::now();
        let mut last_sample = std::time::Instant::now();
        let mut prev_bytes: u64 = 0;
        let mut ema_speed: f64 = 0.0;
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(200));
        loop {
            interval.tick().await;
            if rep_cancel.load(Ordering::SeqCst) || rep_pause.load(Ordering::SeqCst) {
                break;
            }
            let dl = rep_dl.load(Ordering::Relaxed);
            let dt = last_sample.elapsed().as_secs_f64();
            if dt >= 0.30 {
                let delta = dl.saturating_sub(prev_bytes);
                let inst = delta as f64 / dt;
                ema_speed = if ema_speed <= 0.0 {
                    inst
                } else {
                    ema_speed * 0.6 + inst * 0.4
                };
                prev_bytes = dl;
                last_sample = std::time::Instant::now();
            }
            let elapsed = started_at.elapsed().as_secs_f64().max(0.1);
            let speed = if ema_speed > 0.0 {
                ema_speed
            } else {
                dl as f64 / elapsed
            };
            let eta = if total > dl && speed > 1.0 {
                Some(((total - dl) as f64 / speed).ceil() as u64)
            } else {
                None
            };
            rep_state
                .downloads
                .update_progress(&rep_id, dl, Some(total), speed, eta, None);
            emit_downloads_state(&rep_app, &rep_state);
        }
    });

    let mut parallel_cap: Option<u64> = None;
    let mut range_disabled = false;
    let mut stored_handles: Option<Vec<tokio::task::JoinHandle<Result<(), String>>>> = None;
    let mut written0: u64 = 0;
    let mut write_offset0: u64 = 0;
    let mut buf0: Vec<u8> = Vec::with_capacity(FLUSH_THRESHOLD + 64 * 1024);

    let abort_all = |handles: &mut Option<Vec<tokio::task::JoinHandle<Result<(), String>>>>| {
        coord_handle.abort();
        rep_handle.abort();
        if let Some(list) = handles.take() {
            for h in list {
                h.abort();
            }
        }
    };

    loop {
        if cancel_flag.load(Ordering::SeqCst) {
            abort_all(&mut stored_handles);
            return StreamOutcome::Canceled(shared_downloaded.load(Ordering::Relaxed));
        }
        if pause_flag.load(Ordering::SeqCst) {
            abort_all(&mut stored_handles);
            if !buf0.is_empty() {
                let len = buf0.len() as u64;
                if write_all_at_blocking(file.clone(), std::mem::take(&mut buf0), write_offset0)
                    .await
                    .is_ok()
                {
                    written0 += len;
                }
            }
            let _ = file.set_len(written0);
            return StreamOutcome::Paused(written0);
        }

        if parallel_cap.is_none() && !range_disabled {
            use tokio::sync::oneshot::error::TryRecvError;
            match workers_rx.try_recv() {
                Ok(Some(handles)) => {
                    parallel_cap = Some(part);
                    stored_handles = Some(handles);
                }
                Ok(None) | Err(TryRecvError::Closed) => {
                    range_disabled = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        if let Some(cap) = parallel_cap {
            if written0 + (buf0.len() as u64) >= cap {
                break;
            }
        }

        match resp0.chunk().await {
            Ok(Some(chunk)) => {
                let mut pos = written0 + (buf0.len() as u64);
                if parallel_cap.is_none() && !range_disabled && pos + (chunk.len() as u64) >= part {
                    match (&mut workers_rx).await {
                        Ok(Some(handles)) => {
                            parallel_cap = Some(part);
                            stored_handles = Some(handles);
                        }
                        _ => {
                            range_disabled = true;
                        }
                    }
                }

                let take = if let Some(cap) = parallel_cap {
                    chunk.len().min(cap.saturating_sub(pos) as usize)
                } else {
                    chunk.len()
                };
                if take > 0 {
                    buf0.extend_from_slice(&chunk[..take]);
                    shared_downloaded.fetch_add(take as u64, Ordering::Relaxed);
                    pos += take as u64;
                }

                if buf0.len() >= FLUSH_THRESHOLD {
                    let flush_buf = std::mem::replace(
                        &mut buf0,
                        Vec::with_capacity(FLUSH_THRESHOLD + 64 * 1024),
                    );
                    let flush_len = flush_buf.len() as u64;
                    if let Err(err) = write_all_at_blocking(file.clone(), flush_buf, write_offset0).await
                    {
                        abort_all(&mut stored_handles);
                        return StreamOutcome::Failed(shared_downloaded.load(Ordering::Relaxed), err);
                    }
                    write_offset0 += flush_len;
                    written0 += flush_len;
                }

                if parallel_cap.is_some_and(|cap| pos >= cap) {
                    break;
                }
            }
            Ok(None) => break,
            Err(err) => {
                abort_all(&mut stored_handles);
                return StreamOutcome::Failed(
                    shared_downloaded.load(Ordering::Relaxed),
                    format!("Network error: {err}"),
                );
            }
        }
    }

    if !buf0.is_empty() {
        let len = buf0.len() as u64;
        if let Err(err) = write_all_at_blocking(file.clone(), buf0, write_offset0).await {
            abort_all(&mut stored_handles);
            return StreamOutcome::Failed(shared_downloaded.load(Ordering::Relaxed), err);
        }
        written0 += len;
    }
    drop(resp0);

    if let Some(handles) = stored_handles.take() {
        let mut iter = handles.into_iter();
        let (h1, h2, h3) = (iter.next().unwrap(), iter.next().unwrap(), iter.next().unwrap());
        let (r1, r2, r3) = tokio::join!(h1, h2, h3);
        for res in [r1, r2, r3] {
            match res {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    rep_handle.abort();
                    if err == "Paused" || pause_flag.load(Ordering::SeqCst) {
                        let _ = file.set_len(written0);
                        return StreamOutcome::Paused(written0);
                    }
                    cancel_flag.store(true, Ordering::SeqCst);
                    if err == "Canceled" {
                        return StreamOutcome::Canceled(shared_downloaded.load(Ordering::Relaxed));
                    }
                    return StreamOutcome::Failed(shared_downloaded.load(Ordering::Relaxed), err);
                }
                Err(err) => {
                    cancel_flag.store(true, Ordering::SeqCst);
                    rep_handle.abort();
                    return StreamOutcome::Failed(
                        shared_downloaded.load(Ordering::Relaxed),
                        format!("Worker join error: {err}"),
                    );
                }
            }
        }
    } else {
        coord_handle.abort();
        if let Ok(Some(handles)) = workers_rx.try_recv() {
            for h in handles {
                h.abort();
            }
        }
    }

    rep_handle.abort();
    StreamOutcome::Completed(shared_downloaded.load(Ordering::Relaxed))
}

pub fn start_http_download(
    app: AppHandle,
    state: Arc<AppState>,
    url: Url,
    suggested_path: Option<PathBuf>,
    referer: Option<String>,
    is_private: bool,
) {
    tauri::async_runtime::spawn(async move {
        let (ua, dl_settings, keep_signed_in) = {
            let guard = state.inner.read().unwrap();
            (
                guard
                    .browser_settings
                    .effective_user_agent(default_safari_ua())
                    .to_string(),
                guard.browser_settings.downloads.clone(),
                guard.browser_settings.keep_signed_in,
            )
        };
        let default_dir = effective_download_dir(&dl_settings.download_dir);
        let guessed_name = guess_filename_from_url(&url, suggested_path.as_deref());
        let host = url.host_str().unwrap_or("").to_string();

        let (pre_id, pre_cancel) = if !dl_settings.ask_where_to_save {
            let id = uuid::Uuid::new_v4().to_string();
            let cancel_flag = state.downloads.insert_item(DownloadItem {
                id: id.clone(),
                is_private,
                url: url.to_string(),
                filename: guessed_name.clone(),
                path: String::new(),
                host: host.clone(),
                total_bytes: None,
                downloaded_bytes: 0,
                speed_bps: 0.0,
                eta_seconds: None,
                state: DownloadState::Downloading,
                error: None,
                started_at: chrono::Utc::now().to_rfc3339(),
                finished_at: None,
                accepts_ranges: false,
                part_path: None,
            });
            emit_downloads_state(&app, &state);
            show_download_toast_if_enabled(&app, &state);
            (Some(id), Some(cancel_flag))
        } else {
            (None, None)
        };

        let cookie_rx =
            crate::native::get_cookie_header_for_url_native(&app, url.clone(), is_private, keep_signed_in);
        let cookie_header = tokio::time::timeout(std::time::Duration::from_millis(400), cookie_rx)
            .await
            .ok()
            .and_then(|r| r.ok())
            .flatten();

        if pre_cancel.as_ref().is_some_and(|c| c.load(Ordering::SeqCst)) {
            if let Some(id) = pre_id.as_deref() {
                state
                    .downloads
                    .finish_item(id, DownloadState::Canceled, None, Some(0), None);
                emit_downloads_state(&app, &state);
                schedule_download_toast_auto_hide(&app, &state);
            }
            return;
        }

        let mut req = state
            .download_client
            .get(url.clone())
            .header("User-Agent", &ua)
            .header("Accept", "*/*");
        if let Some(ref_url) = referer.as_deref() {
            if ref_url.starts_with("http://") || ref_url.starts_with("https://") {
                req = req.header("Referer", ref_url);
            }
        }
        if let Some(cookie) = cookie_header.as_deref() {
            if !cookie.is_empty() {
                req = req.header("Cookie", cookie);
            }
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                let id = match pre_id {
                    Some(existing) => existing,
                    None => {
                        let new_id = uuid::Uuid::new_v4().to_string();
                        state.downloads.insert_item(DownloadItem {
                            id: new_id.clone(),
                            is_private,
                            url: url.to_string(),
                            filename: guessed_name,
                            path: String::new(),
                            host,
                            total_bytes: None,
                            downloaded_bytes: 0,
                            speed_bps: 0.0,
                            eta_seconds: None,
                            state: DownloadState::Downloading,
                            error: None,
                            started_at: chrono::Utc::now().to_rfc3339(),
                            finished_at: None,
                            accepts_ranges: false,
                            part_path: None,
                        });
                        new_id
                    }
                };
                state.downloads.finish_item(
                    &id,
                    DownloadState::Failed,
                    None,
                    None,
                    Some(format!("Download request failed: {err}")),
                );
                emit_downloads_state(&app, &state);
                show_download_toast_if_enabled(&app, &state);
                schedule_download_toast_auto_hide(&app, &state);
                return;
            }
        };

        if pre_cancel.as_ref().is_some_and(|c| c.load(Ordering::SeqCst)) {
            if let Some(id) = pre_id.as_deref() {
                state
                    .downloads
                    .finish_item(id, DownloadState::Canceled, None, Some(0), None);
                emit_downloads_state(&app, &state);
                schedule_download_toast_auto_hide(&app, &state);
            }
            return;
        }

        if !resp.status().is_success() {
            let status = resp.status();
            let id = match pre_id {
                Some(existing) => existing,
                None => {
                    let new_id = uuid::Uuid::new_v4().to_string();
                    state.downloads.insert_item(DownloadItem {
                        id: new_id.clone(),
                        is_private,
                        url: url.to_string(),
                        filename: guessed_name,
                        path: String::new(),
                        host,
                        total_bytes: None,
                        downloaded_bytes: 0,
                        speed_bps: 0.0,
                        eta_seconds: None,
                        state: DownloadState::Downloading,
                        error: None,
                        started_at: chrono::Utc::now().to_rfc3339(),
                        finished_at: None,
                        accepts_ranges: false,
                        part_path: None,
                    });
                    new_id
                }
            };
            state.downloads.finish_item(
                &id,
                DownloadState::Failed,
                None,
                None,
                Some(format!("HTTP error {status}")),
            );
            emit_downloads_state(&app, &state);
            show_download_toast_if_enabled(&app, &state);
            schedule_download_toast_auto_hide(&app, &state);
            return;
        }

        let cd_filename = resp
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .and_then(filename_from_content_disposition);
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let accepts_ranges = resp
            .headers()
            .get(reqwest::header::ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().contains("bytes"));
        let raw_filename =
            cd_filename.unwrap_or_else(|| guess_filename_from_url(&url, suggested_path.as_deref()));
        let initial_filename =
            ensure_filename_extension(raw_filename, content_type.as_deref(), Some(&url));

        let dest_path = if dl_settings.ask_where_to_save {
            let rx = crate::native::pick_save_path_native(
                &app,
                Some(default_dir.clone()),
                initial_filename.clone(),
            );
            let chosen = tokio::time::timeout(std::time::Duration::from_secs(300), rx)
                .await
                .ok()
                .and_then(|r| r.ok())
                .flatten();
            let Some(path) = chosen else {
                return;
            };
            path
        } else {
            let _ = std::fs::create_dir_all(&default_dir);
            unique_destination_path(&default_dir, &initial_filename)
        };

        if let Some(parent) = dest_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let final_filename = dest_path
            .file_name()
            .and_then(|s| s.to_str())
            .map(sanitize_download_filename)
            .unwrap_or(initial_filename);
        let total_bytes = resp.content_length();

        let (id, cancel_flag) = match (pre_id, pre_cancel) {
            (Some(id), Some(flag)) => {
                state
                    .downloads
                    .update_metadata(&id, Some(&final_filename), Some(&dest_path), total_bytes);
                emit_downloads_state(&app, &state);
                (id, flag)
            }
            _ => {
                let id = uuid::Uuid::new_v4().to_string();
                let flag = state.downloads.insert_item(DownloadItem {
                    id: id.clone(),
                    is_private,
                    url: url.to_string(),
                    filename: final_filename,
                    path: dest_path.to_string_lossy().to_string(),
                    host,
                    total_bytes,
                    downloaded_bytes: 0,
                    speed_bps: 0.0,
                    eta_seconds: None,
                    state: DownloadState::Downloading,
                    error: None,
                    started_at: chrono::Utc::now().to_rfc3339(),
                    finished_at: None,
                    accepts_ranges: false,
                    part_path: None,
                });
                emit_downloads_state(&app, &state);
                show_download_toast_if_enabled(&app, &state);
                (id, flag)
            }
        };

        let part_path = part_path_for(&dest_path);
        let pause_flag = state.downloads.pause_flag_for(&id);
        state
            .downloads
            .set_transfer_paths(&id, Some(&part_path), accepts_ranges);

        #[cfg(unix)]
        let result = if accepts_ranges && total_bytes.is_some_and(|t| t >= 1_048_576) {
            download_parallel_4way(
                resp,
                &url,
                &ua,
                referer.as_deref(),
                cookie_header.as_deref(),
                &part_path,
                &id,
                total_bytes.unwrap(),
                cancel_flag.clone(),
                pause_flag.clone(),
                &app,
                &state,
            )
            .await
        } else {
            stream_single_response_buffered(
                resp,
                &part_path,
                &id,
                total_bytes,
                0,
                &cancel_flag,
                &pause_flag,
                &app,
                &state,
            )
            .await
        };

        #[cfg(not(unix))]
        let result = {
            let _ = accepts_ranges;
            stream_single_response_buffered(
                resp,
                &part_path,
                &id,
                total_bytes,
                0,
                &cancel_flag,
                &pause_flag,
                &app,
                &state,
            )
            .await
        };

        let final_outcome = finalize_or_retry_failed_stream(
            result,
            &url,
            &ua,
            referer.as_deref(),
            cookie_header.as_deref(),
            &part_path,
            &id,
            total_bytes,
            accepts_ranges,
            &cancel_flag,
            &pause_flag,
            &app,
            &state,
        )
        .await;

        apply_stream_outcome(
            final_outcome,
            &part_path,
            &dest_path,
            &id,
            total_bytes,
            accepts_ranges,
            &app,
            &state,
        )
        .await;
    });
}

#[allow(clippy::too_many_arguments)]
async fn finalize_or_retry_failed_stream(
    initial: StreamOutcome,
    url: &Url,
    ua: &str,
    referer: Option<&str>,
    cookie_header: Option<&str>,
    part_path: &Path,
    id: &str,
    total_bytes: Option<u64>,
    accepts_ranges: bool,
    cancel_flag: &Arc<std::sync::atomic::AtomicBool>,
    pause_flag: &Arc<std::sync::atomic::AtomicBool>,
    app: &AppHandle,
    state: &Arc<AppState>,
) -> StreamOutcome {
    const RETRY_DELAYS_MS: [u64; 2] = [1500, 3000];
    let mut outcome = initial;
    if !accepts_ranges {
        return outcome;
    }

    for delay_ms in RETRY_DELAYS_MS {
        let err_msg = match &outcome {
            StreamOutcome::Failed(dl, msg)
                if *dl > 0 && msg.starts_with("Network error:") && part_path.is_file() =>
            {
                msg.clone()
            }
            _ => return outcome,
        };
        if cancel_flag.load(Ordering::SeqCst) {
            let dl = tokio::fs::metadata(part_path).await.map(|m| m.len()).unwrap_or(0);
            return StreamOutcome::Canceled(dl);
        }
        if pause_flag.load(Ordering::SeqCst) {
            let dl = tokio::fs::metadata(part_path).await.map(|m| m.len()).unwrap_or(0);
            return StreamOutcome::Paused(dl);
        }

        // Brief interruptible backoff before retrying via HTTP Range.
        let mut waited = 0u64;
        while waited < delay_ms {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            waited += 150;
            if cancel_flag.load(Ordering::SeqCst) {
                let dl = tokio::fs::metadata(part_path).await.map(|m| m.len()).unwrap_or(0);
                return StreamOutcome::Canceled(dl);
            }
            if pause_flag.load(Ordering::SeqCst) {
                let dl = tokio::fs::metadata(part_path).await.map(|m| m.len()).unwrap_or(0);
                return StreamOutcome::Paused(dl);
            }
        }

        let offset = tokio::fs::metadata(part_path).await.map(|m| m.len()).unwrap_or(0);
        if offset == 0 {
            return outcome;
        }
        let mut req = state
            .download_client
            .get(url.clone())
            .header("User-Agent", ua)
            .header("Accept", "*/*")
            .header("Range", format!("bytes={offset}-"));
        if let Some(ref_url) = referer {
            if ref_url.starts_with("http://") || ref_url.starts_with("https://") {
                req = req.header("Referer", ref_url);
            }
        }
        if let Some(cookie) = cookie_header {
            if !cookie.is_empty() {
                req = req.header("Cookie", cookie);
            }
        }

        let resp = match req.send().await {
            Ok(r) if r.status() == reqwest::StatusCode::PARTIAL_CONTENT => r,
            Ok(r) => {
                outcome = StreamOutcome::Failed(
                    offset,
                    format!("Network error: retry returned HTTP {}", r.status()),
                );
                continue;
            }
            Err(err) => {
                outcome = StreamOutcome::Failed(offset, format!("Network error: {err}"));
                continue;
            }
        };

        let merged_total = resp
            .content_length()
            .map(|rem| offset.saturating_add(rem))
            .or(total_bytes);
        outcome = stream_single_response_buffered(
            resp,
            part_path,
            id,
            merged_total,
            offset,
            cancel_flag,
            pause_flag,
            app,
            state,
        )
        .await;
        if matches!(outcome, StreamOutcome::Failed(_, _)) {
            let _ = err_msg;
            continue;
        }
        return outcome;
    }

    outcome
}

#[allow(clippy::too_many_arguments)]
async fn apply_stream_outcome(
    outcome: StreamOutcome,
    part_path: &Path,
    dest_path: &Path,
    id: &str,
    total_bytes: Option<u64>,
    accepts_ranges: bool,
    app: &AppHandle,
    state: &Arc<AppState>,
) {
    match outcome {
        StreamOutcome::Completed(downloaded) => {
            let _ = tokio::fs::rename(part_path, dest_path).await;
            state.downloads.set_transfer_paths(id, None, accepts_ranges);
            state.downloads.finish_item(
                id,
                DownloadState::Completed,
                Some(dest_path.to_path_buf()),
                Some(downloaded),
                None,
            );
        }
        StreamOutcome::Paused(downloaded) => {
            state.downloads.mark_paused(id, downloaded, total_bytes);
        }
        StreamOutcome::Canceled(downloaded) => {
            let _ = tokio::fs::remove_file(part_path).await;
            state.downloads.set_transfer_paths(id, None, accepts_ranges);
            state.downloads.finish_item(
                id,
                DownloadState::Canceled,
                None,
                Some(downloaded),
                None,
            );
        }
        StreamOutcome::Failed(downloaded, err_msg) => {
            let keep_part = accepts_ranges && downloaded > 0 && part_path.is_file();
            if keep_part {
                let on_disk = tokio::fs::metadata(part_path)
                    .await
                    .map(|m| m.len())
                    .unwrap_or(downloaded);
                state
                    .downloads
                    .set_transfer_paths(id, Some(part_path), true);
                state.downloads.finish_item(
                    id,
                    DownloadState::Failed,
                    None,
                    Some(on_disk),
                    Some(err_msg),
                );
            } else {
                let _ = tokio::fs::remove_file(part_path).await;
                state.downloads.set_transfer_paths(id, None, accepts_ranges);
                state.downloads.finish_item(
                    id,
                    DownloadState::Failed,
                    None,
                    Some(downloaded),
                    Some(err_msg),
                );
            }
        }
    }
    emit_downloads_state(app, state);
    schedule_download_toast_auto_hide(app, state);
}

pub fn resume_http_download(
    app: AppHandle,
    state: Arc<AppState>,
    id: String,
) -> Result<(), String> {
    let Some((item, cancel_flag, pause_flag)) = state.downloads.prepare_resume(&id) else {
        return Err("Download cannot be resumed.".to_string());
    };
    let parsed_url = Url::parse(&item.url).map_err(|_| "Invalid download URL.".to_string())?;
    let dest_path = PathBuf::from(&item.path);
    let part_path = item
        .part_path
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| part_path_for(&dest_path));
    emit_downloads_state(&app, &state);

    tauri::async_runtime::spawn(async move {
        let (ua, keep_signed_in) = {
            let guard = state.inner.read().unwrap();
            (
                guard
                    .browser_settings
                    .effective_user_agent(default_safari_ua())
                    .to_string(),
                guard.browser_settings.keep_signed_in,
            )
        };
        let resume_offset = tokio::fs::metadata(&part_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);

        let cookie_rx = crate::native::get_cookie_header_for_url_native(
            &app,
            parsed_url.clone(),
            item.is_private,
            keep_signed_in,
        );
        let cookie_header = tokio::time::timeout(std::time::Duration::from_millis(400), cookie_rx)
            .await
            .ok()
            .and_then(|r| r.ok())
            .flatten();

        let mut req = state
            .download_client
            .get(parsed_url.clone())
            .header("User-Agent", &ua)
            .header("Accept", "*/*");
        if let Some(cookie) = cookie_header.as_deref() {
            if !cookie.is_empty() {
                req = req.header("Cookie", cookie);
            }
        }
        if resume_offset > 0 {
            req = req.header("Range", format!("bytes={resume_offset}-"));
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                state.downloads.finish_item(
                    &id,
                    DownloadState::Failed,
                    None,
                    Some(resume_offset),
                    Some(format!("Resume failed: {err}")),
                );
                emit_downloads_state(&app, &state);
                schedule_download_toast_auto_hide(&app, &state);
                return;
            }
        };

        let (effective_offset, total_bytes) = if resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
            let total = resp
                .content_length()
                .map(|rem| resume_offset.saturating_add(rem))
                .or(item.total_bytes);
            (resume_offset, total)
        } else if resp.status().is_success() {
            (0, resp.content_length().or(item.total_bytes))
        } else {
            state.downloads.finish_item(
                &id,
                DownloadState::Failed,
                None,
                Some(resume_offset),
                Some(format!("HTTP error {}", resp.status())),
            );
            emit_downloads_state(&app, &state);
            schedule_download_toast_auto_hide(&app, &state);
            return;
        };

        let accepts_ranges = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT
            || resp
                .headers()
                .get(reqwest::header::ACCEPT_RANGES)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.eq_ignore_ascii_case("bytes"))
            || item.accepts_ranges;

        let outcome = stream_single_response_buffered(
            resp,
            &part_path,
            &id,
            total_bytes,
            effective_offset,
            &cancel_flag,
            &pause_flag,
            &app,
            &state,
        )
        .await;

        let final_outcome = finalize_or_retry_failed_stream(
            outcome,
            &parsed_url,
            &ua,
            None,
            cookie_header.as_deref(),
            &part_path,
            &id,
            total_bytes,
            accepts_ranges,
            &cancel_flag,
            &pause_flag,
            &app,
            &state,
        )
        .await;

        apply_stream_outcome(
            final_outcome,
            &part_path,
            &dest_path,
            &id,
            total_bytes,
            accepts_ranges,
            &app,
            &state,
        )
        .await;
    });
    Ok(())
}

pub fn start_data_url_download(
    app: AppHandle,
    state: Arc<AppState>,
    data_url: String,
    suggested_name: Option<String>,
    is_private: bool,
) {
    tauri::async_runtime::spawn(async move {
        let dl_settings = state.inner.read().unwrap().browser_settings.downloads.clone();
        let default_dir = effective_download_dir(&dl_settings.download_dir);

        let (bytes, mime) = match decode_data_url(&data_url) {
            Ok(res) => res,
            Err(err) => {
                let id = uuid::Uuid::new_v4().to_string();
                let base_name = suggested_name
                    .as_deref()
                    .map(sanitize_download_filename)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "download".to_string());
                state.downloads.insert_item(DownloadItem {
                    id: id.clone(),
                    is_private,
                    url: "data:".to_string(),
                    filename: base_name,
                    path: String::new(),
                    host: "local".to_string(),
                    total_bytes: None,
                    downloaded_bytes: 0,
                    speed_bps: 0.0,
                    eta_seconds: None,
                    state: DownloadState::Downloading,
                    error: None,
                    started_at: chrono::Utc::now().to_rfc3339(),
                    finished_at: None,
                    accepts_ranges: false,
                    part_path: None,
                });
                state.downloads.finish_item(
                    &id,
                    DownloadState::Failed,
                    None,
                    None,
                    Some(err),
                );
                emit_downloads_state(&app, &state);
                show_download_toast_if_enabled(&app, &state);
                schedule_download_toast_auto_hide(&app, &state);
                return;
            }
        };

        let base_name = suggested_name
            .as_deref()
            .map(sanitize_download_filename)
            .filter(|s| !s.is_empty() && s != "download")
            .unwrap_or_else(|| {
                if mime.as_deref().is_some_and(|m| m.starts_with("image/")) {
                    "image".to_string()
                } else {
                    "download".to_string()
                }
            });
        let initial_filename = ensure_filename_extension(base_name, mime.as_deref(), None);

        let dest_path = if dl_settings.ask_where_to_save {
            let rx = crate::native::pick_save_path_native(
                &app,
                Some(default_dir.clone()),
                initial_filename.clone(),
            );
            let chosen = tokio::time::timeout(std::time::Duration::from_secs(300), rx)
                .await
                .ok()
                .and_then(|r| r.ok())
                .flatten();
            let Some(path) = chosen else {
                return;
            };
            path
        } else {
            let _ = std::fs::create_dir_all(&default_dir);
            unique_destination_path(&default_dir, &initial_filename)
        };

        if let Some(parent) = dest_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let final_filename = dest_path
            .file_name()
            .and_then(|s| s.to_str())
            .map(sanitize_download_filename)
            .unwrap_or(initial_filename);
        let len = bytes.len() as u64;
        let id = uuid::Uuid::new_v4().to_string();

        state.downloads.insert_item(DownloadItem {
            id: id.clone(),
            is_private,
            url: "data:".to_string(),
            filename: final_filename,
            path: dest_path.to_string_lossy().to_string(),
            host: "local".to_string(),
            total_bytes: Some(len),
            downloaded_bytes: 0,
            speed_bps: 0.0,
            eta_seconds: None,
            state: DownloadState::Downloading,
            error: None,
            started_at: chrono::Utc::now().to_rfc3339(),
            finished_at: None,
            accepts_ranges: false,
            part_path: None,
        });

        match tokio::fs::write(&dest_path, &bytes).await {
            Ok(()) => {
                state.downloads.finish_item(
                    &id,
                    DownloadState::Completed,
                    Some(dest_path),
                    Some(len),
                    None,
                );
            }
            Err(err) => {
                state.downloads.finish_item(
                    &id,
                    DownloadState::Failed,
                    None,
                    None,
                    Some(format!("Write error: {err}")),
                );
            }
        }
        emit_downloads_state(&app, &state);
        show_download_toast_if_enabled(&app, &state);
        schedule_download_toast_auto_hide(&app, &state);
    });
}

#[allow(dead_code)]
pub fn start_temp_file_download(
    app: AppHandle,
    state: Arc<AppState>,
    temp_path: PathBuf,
    suggested_name: Option<String>,
    mime: Option<String>,
    is_private: bool,
) {
    tauri::async_runtime::spawn(async move {
        let dl_settings = state.inner.read().unwrap().browser_settings.downloads.clone();
        let default_dir = effective_download_dir(&dl_settings.download_dir);

        let base_name = suggested_name
            .as_deref()
            .map(sanitize_download_filename)
            .filter(|s| !s.is_empty() && s != "download")
            .unwrap_or_else(|| {
                if mime.as_deref().is_some_and(|m| m.starts_with("video/")) {
                    "video".to_string()
                } else if mime.as_deref().is_some_and(|m| m.starts_with("audio/")) {
                    "audio".to_string()
                } else if mime.as_deref().is_some_and(|m| m.starts_with("image/")) {
                    "image".to_string()
                } else {
                    "download".to_string()
                }
            });
        let initial_filename = ensure_filename_extension(base_name, mime.as_deref(), None);

        let dest_path = if dl_settings.ask_where_to_save {
            let rx = crate::native::pick_save_path_native(
                &app,
                Some(default_dir.clone()),
                initial_filename.clone(),
            );
            let chosen = tokio::time::timeout(std::time::Duration::from_secs(300), rx)
                .await
                .ok()
                .and_then(|r| r.ok())
                .flatten();
            let Some(path) = chosen else {
                let _ = tokio::fs::remove_file(&temp_path).await;
                return;
            };
            path
        } else {
            let _ = std::fs::create_dir_all(&default_dir);
            unique_destination_path(&default_dir, &initial_filename)
        };

        if let Some(parent) = dest_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let final_filename = dest_path
            .file_name()
            .and_then(|s| s.to_str())
            .map(sanitize_download_filename)
            .unwrap_or(initial_filename);
        let len = tokio::fs::metadata(&temp_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        let id = uuid::Uuid::new_v4().to_string();

        state.downloads.insert_item(DownloadItem {
            id: id.clone(),
            is_private,
            url: "blob:".to_string(),
            filename: final_filename,
            path: dest_path.to_string_lossy().to_string(),
            host: "local".to_string(),
            total_bytes: Some(len),
            downloaded_bytes: 0,
            speed_bps: 0.0,
            eta_seconds: None,
            state: DownloadState::Downloading,
            error: None,
            started_at: chrono::Utc::now().to_rfc3339(),
            finished_at: None,
            accepts_ranges: false,
            part_path: None,
        });

        let move_res = match tokio::fs::rename(&temp_path, &dest_path).await {
            Ok(()) => Ok(()),
            Err(_) => {
                let copy_res = tokio::fs::copy(&temp_path, &dest_path).await.map(|_| ());
                let _ = tokio::fs::remove_file(&temp_path).await;
                copy_res
            }
        };

        match move_res {
            Ok(()) => {
                state.downloads.finish_item(
                    &id,
                    DownloadState::Completed,
                    Some(dest_path),
                    Some(len),
                    None,
                );
            }
            Err(err) => {
                let _ = tokio::fs::remove_file(&temp_path).await;
                state.downloads.finish_item(
                    &id,
                    DownloadState::Failed,
                    None,
                    None,
                    Some(format!("Save error: {err}")),
                );
            }
        }
        emit_downloads_state(&app, &state);
        show_download_toast_if_enabled(&app, &state);
        schedule_download_toast_auto_hide(&app, &state);
    });
}
