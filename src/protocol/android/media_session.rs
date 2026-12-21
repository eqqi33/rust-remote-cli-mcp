use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::domain::security::push_audit;
use crate::infra::platform::media::{self, SpeakerPlayer, SystemAudioCapturer, WebcamCapturer};
use crate::protocol::android::transport::{ClientTransport, FRAME_AUDIO, FRAME_CAMERA};

const MEDIA_AUTO_OFF_LIMIT: Duration = Duration::from_secs(5 * 60);
const PTT_ECHO_SUPPRESS_DURATION: Duration = Duration::from_millis(450);

pub struct MediaSession {
    audio_cap: Option<SystemAudioCapturer>,
    webcam_cap: Option<(WebcamCapturer, Instant)>,
    speaker_out: Option<(SpeakerPlayer, Instant)>,
    ptt_echo_suppress_until: Instant,
}

impl Default for MediaSession {
    fn default() -> Self {
        Self {
            audio_cap: None,
            webcam_cap: None,
            speaker_out: None,
            ptt_echo_suppress_until: Instant::now() - Duration::from_secs(1),
        }
    }
}

impl MediaSession {
    fn send_media_state(&self, tls: &mut ClientTransport) {
        let _ = tls.write_json(&json!({
            "type": "media_state",
            "audio": self.audio_cap.is_some(),
            "camera": self.webcam_cap.is_some(),
            "talkback": self.speaker_out.is_some(),
        }));
    }

    pub fn feed_mic_pcm(&mut self, pcm: &[u8]) {
        if let Some((ref mut player, ref mut last_tb)) = self.speaker_out {
            player.write_pcm(pcm);
            let now = Instant::now();
            *last_tb = now;
            // Suppress WASAPI loopback for 450ms while PTT is transmitting to prevent echo loop
            self.ptt_echo_suppress_until = now + PTT_ECHO_SUPPRESS_DURATION;
        }
    }

    pub fn toggle_audio(
        &mut self,
        enabled: bool,
        tls: &mut ClientTransport,
        audit_logs: &Arc<Mutex<VecDeque<String>>>,
    ) {
        if enabled {
            if self.audio_cap.is_none() {
                match SystemAudioCapturer::start() {
                    Ok(cap) => {
                        self.audio_cap = Some(cap);
                        push_audit(audit_logs, "[Android] System audio streaming ON");
                        self.send_media_state(tls);
                    }
                    Err(e) => {
                        push_audit(audit_logs, &format!("[Android] System audio FAILED: {e}"));
                        let _ = tls.write_json(&json!({"type":"media_error","feature":"audio","message":e}));
                    }
                }
            }
        } else {
            self.audio_cap = None;
            push_audit(audit_logs, "[Android] System audio streaming OFF (muted)");
            self.send_media_state(tls);
        }
    }

    pub fn apply_step_up(
        &mut self,
        feat: &str,
        result: Result<(bool, bool), String>,
        peer: SocketAddr,
        tls: &mut ClientTransport,
        audit_logs: &Arc<Mutex<VecDeque<String>>>,
    ) {
        match result {
            Ok((want_cam, want_tb)) => {
                let mut any_started = false;
                if want_cam && self.webcam_cap.is_none() {
                    match WebcamCapturer::start() {
                        Ok(cam) => {
                            self.webcam_cap = Some((cam, Instant::now()));
                            any_started = true;
                            push_audit(
                                audit_logs,
                                &format!("[AUDIT] [SECURITY] Remote CAMERA ACTIVATED via Step-Up 2FA ({feat}) by {peer} (auto-off 5m, zero recording)"),
                            );
                        }
                        Err(e) => {
                            push_audit(audit_logs, &format!("[Android] Remote CAMERA FAILED: {e}"));
                            let _ = tls.write_json(&json!({"type":"media_error","feature":"camera","message":e}));
                        }
                    }
                }
                if want_tb && self.speaker_out.is_none() {
                    match SpeakerPlayer::open() {
                        Ok(sp) => {
                            self.speaker_out = Some((sp, Instant::now()));
                            any_started = true;
                            push_audit(
                                audit_logs,
                                &format!("[AUDIT] [SECURITY] Remote TALKBACK (Mic->Speaker) ACTIVATED via Step-Up 2FA ({feat}) by {peer} (auto-off 5m, zero recording)"),
                            );
                        }
                        Err(e) => {
                            push_audit(audit_logs, &format!("[Android] Remote TALKBACK FAILED: {e}"));
                            let _ = tls.write_json(&json!({"type":"media_error","feature":"talkback","message":e}));
                        }
                    }
                }
                if any_started {
                    media::play_security_chime();
                }
                self.send_media_state(tls);
            }
            Err(msg) => {
                push_audit(
                    audit_logs,
                    &format!("[AUDIT] [SECURITY] Step-Up 2FA DENIED for '{feat}' from {peer}: {msg}"),
                );
                let _ = tls.write_json(&json!({"type":"media_error","feature":feat,"message":msg}));
            }
        }
    }

    pub fn stop_camera(
        &mut self,
        tls: &mut ClientTransport,
        audit_logs: &Arc<Mutex<VecDeque<String>>>,
    ) {
        if self.webcam_cap.take().is_some() {
            push_audit(audit_logs, "[AUDIT] [SECURITY] Remote CAMERA STOPPED (LED off)");
        }
        self.send_media_state(tls);
    }

    pub fn stop_talkback(
        &mut self,
        tls: &mut ClientTransport,
        audit_logs: &Arc<Mutex<VecDeque<String>>>,
    ) {
        if self.speaker_out.take().is_some() {
            push_audit(audit_logs, "[AUDIT] [SECURITY] Remote TALKBACK STOPPED");
        }
        self.send_media_state(tls);
    }

    /// Streams queued audio/webcam frames and enforces the 5-minute anti-spyware auto-off timer.
    /// Returns `Ok(true)` if any wire traffic was emitted.
    pub fn tick_and_stream(
        &mut self,
        tls: &mut ClientTransport,
        audit_logs: &Arc<Mutex<VecDeque<String>>>,
    ) -> Result<bool, String> {
        let mut sent = false;

        if let Some(ref cap) = self.audio_cap {
            let suppress_echo = Instant::now() < self.ptt_echo_suppress_until;
            for _ in 0..4 {
                if let Some(pcm) = cap.try_recv() {
                    if !suppress_echo {
                        tls.write_frame(FRAME_AUDIO, &pcm)?;
                        sent = true;
                    }
                } else {
                    break;
                }
            }
        }

        if let Some((ref cam, started_at)) = self.webcam_cap {
            if started_at.elapsed() >= MEDIA_AUTO_OFF_LIMIT {
                self.webcam_cap = None;
                push_audit(audit_logs, "[AUDIT] [SECURITY] Remote CAMERA auto-off after 5m limit");
                self.send_media_state(tls);
                sent = true;
            } else if let Some(jpeg) = cam.try_recv() {
                tls.write_frame(FRAME_CAMERA, &jpeg)?;
                sent = true;
            }
        }

        if let Some((_, last_tb)) = self.speaker_out {
            if last_tb.elapsed() >= MEDIA_AUTO_OFF_LIMIT {
                self.speaker_out = None;
                push_audit(audit_logs, "[AUDIT] [SECURITY] Remote TALKBACK auto-off after 5m idle");
                self.send_media_state(tls);
                sent = true;
            }
        }

        Ok(sent)
    }
}
