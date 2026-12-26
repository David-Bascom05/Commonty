//! The microphone, a thread of the sitting: begun with the device's `behind`, it
//! holds the stream open until the recording stops or the sitting ends (a lock
//! closes the microphone within a moment), and delivers 16 kHz mono samples.
use commonty_app_device::device::Device;
use commonty_voice_mic::Mic;
use commonty_voice_run::{Capture, Sink, Source};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

pub struct Microphone {
    device: Device,
}

impl Microphone {
    pub fn new(device: Device) -> Microphone {
        Microphone { device }
    }
}

struct Open {
    stop: Arc<AtomicBool>,
    level: Arc<AtomicU32>,
    done: mpsc::Receiver<()>,
}

impl Capture for Open {
    fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // the stream is closed before this returns, so nothing is heard after the call
        let _ = self.done.recv_timeout(Duration::from_secs(2));
    }
}

impl Source for Microphone {
    fn open(&self, name: Option<&str>, sink: Sink) -> Result<Box<dyn Capture>, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let level = Arc::new(AtomicU32::new(0));
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let (st, lv, name) = (stop.clone(), level.clone(), name.map(String::from));
        let began = self.device.behind(crate::APP, move |sitting| {
            match Mic::open(name.as_deref(), sink) {
                Ok(mic) => {
                    let _ = ready_tx.send(Ok(()));
                    while sitting.now() && !st.load(Ordering::SeqCst) {
                        lv.store(mic.level().to_bits(), Ordering::Relaxed);
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    drop(mic);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                }
            }
            let _ = done_tx.send(());
        });
        if !began {
            return Err("locked".into());
        }
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Box::new(Open { stop, level, done: done_rx })),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the microphone thread ended".into()),
        }
    }
}
