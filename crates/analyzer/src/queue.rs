//! File de travaux de fond : priorités, plusieurs fils, pause et annulation immédiate.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use parking_lot::{Condvar, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// Analyse nocturne ou d'un dossier entier.
    Idle,
    Normal,
    /// Morceau que l'utilisateur vient de charger sur un deck.
    Urgent,
}

struct Pending<T> {
    priority: Priority,
    seq: u64,
    job: T,
}

struct State<K, T> {
    pending: HashMap<K, Pending<T>>,
    running: HashMap<K, Arc<AtomicBool>>,
    seq: u64,
    paused: bool,
    closed: bool,
}

struct Shared<K, T> {
    state: Mutex<State<K, T>>,
    wake: Condvar,
    idle: Condvar,
}

/// Compteurs affichés dans l'interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueueStatus {
    pub pending: usize,
    pub running: usize,
    pub paused: bool,
}

pub struct JobQueue<K, T> {
    shared: Arc<Shared<K, T>>,
    threads: Vec<JoinHandle<()>>,
}

impl<K, T> JobQueue<K, T>
where
    K: Eq + Hash + Clone + Send + 'static,
    T: Send + 'static,
{
    /// `work` reçoit la clé, le travail et un drapeau d'annulation à consulter régulièrement.
    pub fn new(name: &str, workers: usize, work: impl Fn(&K, T, &AtomicBool) + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                pending: HashMap::new(),
                running: HashMap::new(),
                seq: 0,
                paused: false,
                closed: false,
            }),
            wake: Condvar::new(),
            idle: Condvar::new(),
        });
        let work = Arc::new(work);
        let threads = (0..workers.max(1))
            .filter_map(|i| {
                let (s, w) = (shared.clone(), work.clone());
                std::thread::Builder::new()
                    .name(format!("{name}-{i}"))
                    .spawn(move || run(&s, &*w))
                    .map_err(|e| tracing::error!(error = %e, "fil d'analyse indisponible"))
                    .ok()
            })
            .collect();
        Self { shared, threads }
    }

    /// Ajoute un travail. S'il est déjà en attente, sa priorité ne peut que monter.
    pub fn push(&self, key: K, priority: Priority, job: T) {
        let mut s = self.shared.state.lock();
        if s.running.get(&key).is_some_and(|c| !c.load(Ordering::Relaxed)) {
            return;
        }
        s.seq += 1;
        let seq = s.seq;
        let priority = s.pending.get(&key).map_or(priority, |p| p.priority.max(priority));
        s.pending.insert(key, Pending { priority, seq, job });
        drop(s);
        self.shared.wake.notify_one();
    }

    pub fn cancel(&self, key: &K) {
        let mut s = self.shared.state.lock();
        s.pending.remove(key);
        if let Some(c) = s.running.get(key) {
            c.store(true, Ordering::Release);
        }
    }

    pub fn cancel_all(&self) {
        let mut s = self.shared.state.lock();
        s.pending.clear();
        s.running.values().for_each(|c| c.store(true, Ordering::Release));
    }

    pub fn set_paused(&self, on: bool) {
        self.shared.state.lock().paused = on;
        self.shared.wake.notify_all();
    }

    pub fn status(&self) -> QueueStatus {
        let s = self.shared.state.lock();
        QueueStatus { pending: s.pending.len(), running: s.running.len(), paused: s.paused }
    }

    /// Attend que tout soit terminé (utilisé par la CLI et les tests).
    pub fn wait_idle(&self) {
        let mut s = self.shared.state.lock();
        while !(s.pending.is_empty() && s.running.is_empty()) {
            self.shared.idle.wait(&mut s);
        }
    }
}

fn run<K: Eq + Hash + Clone, T>(sh: &Shared<K, T>, work: &(impl Fn(&K, T, &AtomicBool) + ?Sized)) {
    loop {
        let (key, job, cancel) = {
            let mut s = sh.state.lock();
            loop {
                if s.closed {
                    return;
                }
                let next = if s.paused {
                    None
                } else {
                    s.pending
                        .iter()
                        .filter(|(k, _)| !s.running.contains_key(k))
                        .max_by_key(|(_, p)| (p.priority, std::cmp::Reverse(p.seq)))
                        .map(|(k, _)| k.clone())
                };
                if let Some(k) = next
                    && let Some(p) = s.pending.remove(&k)
                {
                    let c = Arc::new(AtomicBool::new(false));
                    s.running.insert(k.clone(), c.clone());
                    break (k, p.job, c);
                }
                sh.wake.wait(&mut s);
            }
        };
        // Un fichier corrompu ne doit pas emporter le fil avec lui.
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&key, job, &cancel)));
        if r.is_err() {
            tracing::error!("un travail de fond a échoué brutalement ; la file continue");
        }
        let mut s = sh.state.lock();
        s.running.remove(&key);
        if s.pending.is_empty() && s.running.is_empty() {
            sh.idle.notify_all();
        } else {
            sh.wake.notify_one();
        }
    }
}

impl<K, T> Drop for JobQueue<K, T> {
    fn drop(&mut self) {
        {
            let mut s = self.shared.state.lock();
            s.closed = true;
            s.pending.clear();
            s.running.values().for_each(|c| c.store(true, Ordering::Release));
        }
        self.shared.wake.notify_all();
        for t in self.threads.drain(..) {
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    #[test]
    fn urgent_jobs_run_first_and_duplicates_merge() {
        let order = Arc::new(Mutex::new(vec![]));
        let o = order.clone();
        let q = JobQueue::new("t", 1, move |k: &u32, _: (), _: &AtomicBool| o.lock().push(*k));
        q.set_paused(true);
        for k in 0..5 {
            q.push(k, Priority::Idle, ());
        }
        q.push(9, Priority::Normal, ());
        q.push(3, Priority::Urgent, ());
        assert_eq!(q.status().pending, 6);
        q.set_paused(false);
        q.wait_idle();
        assert_eq!(*order.lock(), vec![3, 9, 0, 1, 2, 4]);
    }

    #[test]
    fn cancellation_is_fast_and_panics_are_contained() {
        let done = Arc::new(AtomicUsize::new(0));
        let d = done.clone();
        let q = JobQueue::new("t", 2, move |k: &u32, _: (), c: &AtomicBool| {
            if *k == 1 {
                panic!("fichier piégé");
            }
            while !c.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            d.fetch_add(1, Ordering::Relaxed);
        });
        for k in 0..10 {
            q.push(k, Priority::Normal, ());
        }
        std::thread::sleep(Duration::from_millis(30));
        let t = Instant::now();
        q.cancel(&0);
        q.cancel_all();
        q.wait_idle();
        assert!(t.elapsed() < Duration::from_millis(500));
        assert!((1..=3).contains(&done.load(Ordering::Relaxed)));
        assert_eq!(q.status(), QueueStatus::default());
    }
}
