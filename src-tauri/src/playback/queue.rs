use std::sync::{Arc, Mutex};

use rand::{rngs::OsRng, seq::SliceRandom};

use crate::{
    domain::{
        events::{QueueChangedEvent, VersionedEvent},
        model::{PlaybackMode, QueueItem, QueueItemState, QueueSnapshot, Track},
        AppError, AppErrorKind,
    },
    providers::media::now_ms,
    storage::PlaybackQueueStore,
};

pub type QueueEventSink = Arc<dyn Fn(VersionedEvent<QueueChangedEvent>) + Send + Sync>;

pub struct PlaybackQueue {
    store: Arc<PlaybackQueueStore>,
    state: Mutex<QueueState>,
    mutation: Mutex<()>,
    sink: Mutex<Option<QueueEventSink>>,
}

#[derive(Clone, Default)]
struct QueueState {
    snapshot: QueueSnapshot,
    history: Vec<u64>,
    prepared_next: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueRemoval {
    pub removed_current: bool,
    pub snapshot: QueueSnapshot,
}

impl PlaybackQueue {
    pub fn restore(store: Arc<PlaybackQueueStore>) -> Result<Self, AppError> {
        let snapshot = store.load()?;
        Ok(Self {
            store,
            state: Mutex::new(QueueState {
                snapshot,
                history: Vec::new(),
                prepared_next: None,
            }),
            mutation: Mutex::new(()),
            sink: Mutex::new(None),
        })
    }

    pub fn set_event_sink(&self, sink: QueueEventSink) {
        *self.sink.lock().unwrap_or_else(|error| error.into_inner()) = Some(sink);
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .snapshot
            .clone()
    }

    pub fn volume(&self) -> Result<Option<f32>, AppError> {
        self.store.load_volume()
    }

    pub fn set_volume(&self, volume: f32) -> Result<(), AppError> {
        self.store.save_volume(volume)
    }

    pub fn current(&self) -> Option<Track> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        current_item(&state.snapshot).map(|item| item.track.clone())
    }

    pub fn prepare_next(&self) -> Option<Track> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(index) = prepared_next_index(&state) {
            return Some(state.snapshot.items[index].track.clone());
        }
        let Some(target) = next_index(&state.snapshot, state.snapshot.current_index) else {
            state.prepared_next = None;
            return None;
        };
        state.prepared_next = (state.snapshot.mode == PlaybackMode::Shuffle)
            .then_some(state.snapshot.items[target].queue_id);
        Some(state.snapshot.items[target].track.clone())
    }

    pub fn insert(&self, track: Track, index: Option<usize>) -> Result<QueueItem, AppError> {
        self.mutate(|state| {
            let index = index.unwrap_or(state.snapshot.items.len());
            if index > state.snapshot.items.len() {
                return Err(queue_error(
                    AppErrorKind::InvalidInput,
                    "queue_index_out_of_range",
                ));
            }
            let item = QueueItem {
                queue_id: state.snapshot.next_queue_id,
                track,
                added_at_ms: now_ms(),
                state: QueueItemState::Pending,
            };
            state.snapshot.next_queue_id = state
                .snapshot
                .next_queue_id
                .checked_add(1)
                .ok_or_else(|| queue_error(AppErrorKind::Internal, "queue_id_exhausted"))?;
            if state
                .snapshot
                .current_index
                .is_some_and(|current| index <= current)
            {
                state.snapshot.current_index =
                    state.snapshot.current_index.map(|current| current + 1);
            }
            state.prepared_next = None;
            state.snapshot.items.insert(index, item.clone());
            Ok(Some(item))
        })
        .map(|item| item.expect("insert always mutates"))
    }

    pub fn insert_many(
        &self,
        tracks: Vec<Track>,
        index: Option<usize>,
    ) -> Result<Vec<QueueItem>, AppError> {
        if tracks.is_empty() {
            return Ok(Vec::new());
        }
        self.mutate(|state| {
            let index = index.unwrap_or(state.snapshot.items.len());
            if index > state.snapshot.items.len() {
                return Err(queue_error(
                    AppErrorKind::InvalidInput,
                    "queue_index_out_of_range",
                ));
            }

            let added_at_ms = now_ms();
            let next_queue_id = state
                .snapshot
                .next_queue_id
                .checked_add(tracks.len() as u64)
                .ok_or_else(|| queue_error(AppErrorKind::Internal, "queue_id_exhausted"))?;
            let mut items = Vec::with_capacity(tracks.len());
            for (queue_id, track) in (state.snapshot.next_queue_id..next_queue_id).zip(tracks) {
                let item = QueueItem {
                    queue_id,
                    track,
                    added_at_ms,
                    state: QueueItemState::Pending,
                };
                items.push(item);
            }
            state.snapshot.next_queue_id = next_queue_id;

            if state
                .snapshot
                .current_index
                .is_some_and(|current| index <= current)
            {
                state.snapshot.current_index = state
                    .snapshot
                    .current_index
                    .map(|current| current + items.len());
            }
            state.prepared_next = None;
            state.snapshot.items.splice(index..index, items.clone());
            Ok(Some(items))
        })
        .map(|items| items.expect("insert_many always mutates"))
    }

    pub fn play_now(&self, track: Track) -> Result<Track, AppError> {
        self.mutate(|state| {
            let index = state
                .snapshot
                .current_index
                .map_or(state.snapshot.items.len(), |current| current + 1);
            let item = QueueItem {
                queue_id: state.snapshot.next_queue_id,
                track,
                added_at_ms: now_ms(),
                state: QueueItemState::Pending,
            };
            state.snapshot.next_queue_id = state
                .snapshot
                .next_queue_id
                .checked_add(1)
                .ok_or_else(|| queue_error(AppErrorKind::Internal, "queue_id_exhausted"))?;
            push_history(state);
            state.prepared_next = None;
            state.snapshot.items.insert(index, item.clone());
            state.snapshot.current_index = Some(index);
            state.snapshot.position_ms = 0;
            Ok(Some(item.track))
        })
        .map(|track| track.expect("play_now always mutates"))
    }

    pub fn play(&self, queue_id: u64) -> Result<Track, AppError> {
        self.mutate(|state| {
            let index = state
                .snapshot
                .items
                .iter()
                .position(|item| item.queue_id == queue_id)
                .ok_or_else(|| queue_error(AppErrorKind::NotFound, "queue_item_not_found"))?;
            if state.snapshot.current_index == Some(index) {
                return Ok(None);
            }
            push_history(state);
            state.prepared_next = None;
            state.snapshot.current_index = Some(index);
            state.snapshot.position_ms = 0;
            Ok(Some(()))
        })?;
        self.current()
            .ok_or_else(|| queue_error(AppErrorKind::NotFound, "queue_item_not_found"))
    }

    pub fn clear(&self) -> Result<QueueSnapshot, AppError> {
        self.mutate(|state| {
            if state.snapshot.items.is_empty() {
                return Ok(None);
            }
            state.snapshot.items.clear();
            state.snapshot.current_index = None;
            state.snapshot.position_ms = 0;
            state.history.clear();
            state.prepared_next = None;
            Ok(Some(()))
        })?;
        Ok(self.snapshot())
    }

    pub fn reorder(&self, queue_id: u64, new_index: usize) -> Result<QueueSnapshot, AppError> {
        self.mutate(|state| {
            let old_index = state
                .snapshot
                .items
                .iter()
                .position(|item| item.queue_id == queue_id)
                .ok_or_else(|| queue_error(AppErrorKind::NotFound, "queue_item_not_found"))?;
            if new_index >= state.snapshot.items.len() {
                return Err(queue_error(
                    AppErrorKind::InvalidInput,
                    "queue_index_out_of_range",
                ));
            }
            if old_index == new_index {
                return Ok(None);
            }
            let current_id = current_item(&state.snapshot).map(|item| item.queue_id);
            let item = state.snapshot.items.remove(old_index);
            state.snapshot.items.insert(new_index, item);
            state.prepared_next = None;
            state.snapshot.current_index = current_id.and_then(|current_id| {
                state
                    .snapshot
                    .items
                    .iter()
                    .position(|item| item.queue_id == current_id)
            });
            Ok(Some(()))
        })?;
        Ok(self.snapshot())
    }

    pub fn remove(&self, queue_id: u64) -> Result<QueueRemoval, AppError> {
        let removed_current = self.mutate(|state| {
            let index = state
                .snapshot
                .items
                .iter()
                .position(|item| item.queue_id == queue_id)
                .ok_or_else(|| queue_error(AppErrorKind::NotFound, "queue_item_not_found"))?;
            let removed_current = state.snapshot.current_index == Some(index);
            if removed_current || state.prepared_next == Some(queue_id) {
                state.prepared_next = None;
            }
            state.snapshot.items.remove(index);
            state.snapshot.current_index =
                match (state.snapshot.current_index, state.snapshot.items.len()) {
                    (_, 0) => None,
                    (Some(current), _) if current > index => Some(current - 1),
                    (Some(_), len) if removed_current => Some(index.min(len - 1)),
                    (current, _) => current,
                };
            if removed_current {
                state.snapshot.position_ms = 0;
            }
            Ok(Some(removed_current))
        })?;
        Ok(QueueRemoval {
            removed_current: removed_current.expect("remove mutates"),
            snapshot: self.snapshot(),
        })
    }

    pub fn set_mode(&self, mode: PlaybackMode) -> Result<QueueSnapshot, AppError> {
        self.mutate(|state| {
            if state.snapshot.mode == mode {
                return Ok(None);
            }
            state.snapshot.mode = mode;
            state.prepared_next = None;
            Ok(Some(()))
        })?;
        Ok(self.snapshot())
    }

    pub fn set_position(&self, position_ms: u64) -> Result<(), AppError> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.snapshot.position_ms == position_ms {
            return Ok(());
        }
        let previous = state.snapshot.position_ms;
        state.snapshot.position_ms = position_ms;
        if let Err(error) = self.store.save(&state.snapshot) {
            state.snapshot.position_ms = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn next(&self) -> Result<Option<Track>, AppError> {
        self.advance(true)
    }

    pub fn previous(&self) -> Result<Option<Track>, AppError> {
        self.advance(false)
    }

    fn advance(&self, forward: bool) -> Result<Option<Track>, AppError> {
        self.mutate(|state| {
            if state.snapshot.items.is_empty() {
                return Ok(None);
            }
            let current = state.snapshot.current_index;
            let target = if forward {
                prepared_next_index(state).or_else(|| next_index(&state.snapshot, current))
            } else {
                previous_index(state, current)
            };
            let Some(target) = target else {
                return Ok(None);
            };
            if forward || state.snapshot.mode != PlaybackMode::Shuffle {
                push_history(state);
            }
            state.prepared_next = None;
            state.snapshot.current_index = Some(target);
            state.snapshot.position_ms = 0;
            Ok(Some(Some(state.snapshot.items[target].track.clone())))
        })
        .map(|track| track.flatten())
    }

    fn mutate<T>(
        &self,
        update: impl FnOnce(&mut QueueState) -> Result<Option<T>, AppError>,
    ) -> Result<Option<T>, AppError> {
        let _mutation = self
            .mutation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let backup = state.clone();
        let Some(result) = update(&mut state)? else {
            *state = backup;
            return Ok(None);
        };
        state.snapshot.revision = state.snapshot.revision.saturating_add(1);
        if let Err(error) = self.store.save(&state.snapshot) {
            *state = backup;
            return Err(error);
        }
        let event = VersionedEvent {
            version: state.snapshot.revision,
            payload: QueueChangedEvent {
                revision: state.snapshot.revision,
                current_index: state.snapshot.current_index,
                item_ids: state
                    .snapshot
                    .items
                    .iter()
                    .map(|item| item.queue_id)
                    .collect(),
            },
        };
        drop(state);
        let sink = self
            .sink
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(sink) = sink {
            sink(event);
        }
        Ok(Some(result))
    }
}

fn next_index(snapshot: &QueueSnapshot, current: Option<usize>) -> Option<usize> {
    let Some(current) = current else {
        return (!snapshot.items.is_empty()).then_some(0);
    };
    match snapshot.mode {
        PlaybackMode::Sequential => (current + 1 < snapshot.items.len()).then_some(current + 1),
        PlaybackMode::Loop => Some((current + 1) % snapshot.items.len()),
        PlaybackMode::RepeatOne => Some(current),
        PlaybackMode::Shuffle => shuffle_index(snapshot, current),
    }
}

fn prepared_next_index(state: &QueueState) -> Option<usize> {
    if state.snapshot.mode != PlaybackMode::Shuffle {
        return None;
    }
    let queue_id = state.prepared_next?;
    state
        .snapshot
        .items
        .iter()
        .position(|item| item.queue_id == queue_id)
}

fn previous_index(state: &mut QueueState, current: Option<usize>) -> Option<usize> {
    let Some(current) = current else {
        return state.snapshot.items.len().checked_sub(1);
    };
    match state.snapshot.mode {
        PlaybackMode::Sequential => current.checked_sub(1),
        PlaybackMode::Loop => {
            Some((current + state.snapshot.items.len() - 1) % state.snapshot.items.len())
        }
        PlaybackMode::RepeatOne => Some(current),
        PlaybackMode::Shuffle => {
            while let Some(queue_id) = state.history.pop() {
                if let Some(index) = state
                    .snapshot
                    .items
                    .iter()
                    .position(|item| item.queue_id == queue_id)
                {
                    return Some(index);
                }
            }
            None
        }
    }
}

fn shuffle_index(snapshot: &QueueSnapshot, current: usize) -> Option<usize> {
    let candidates = (0..snapshot.items.len())
        .filter(|index| *index != current)
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return Some(current);
    }
    candidates.choose(&mut OsRng).copied()
}

fn current_item(snapshot: &QueueSnapshot) -> Option<&QueueItem> {
    snapshot
        .current_index
        .and_then(|index| snapshot.items.get(index))
}

fn push_history(state: &mut QueueState) {
    if let Some(current) = current_item(&state.snapshot) {
        state.history.push(current.queue_id);
    }
}

fn queue_error(kind: AppErrorKind, code: &str) -> AppError {
    AppError::new(kind, code, "playback queue command failed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{model::Availability, MusicSource, SourceTrackId},
        storage::Database,
    };

    fn queue() -> PlaybackQueue {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        PlaybackQueue::restore(Arc::new(PlaybackQueueStore::new(database))).expect("restore queue")
    }

    fn track(id: &str) -> Track {
        Track {
            id: SourceTrackId::new(MusicSource::Netease, id).expect("track ID"),
            title: format!("Track {id}"),
            artists: Vec::new(),
            album: None,
            duration_ms: 10_000,
            qualities: Vec::new(),
            availability: Availability::Available,
            introduction: None,
        }
    }

    #[test]
    fn insert_reorder_and_remove_preserve_current_identity() {
        let queue = queue();
        let first = queue.insert(track("1"), None).expect("insert first");
        let second = queue.insert(track("2"), None).expect("insert second");
        queue.play_now(track("3")).expect("play third");
        queue.reorder(second.queue_id, 0).expect("reorder second");
        assert_eq!(queue.current().expect("current").id.native_id, "3");
        let removal = queue.remove(second.queue_id).expect("remove second");
        assert!(!removal.removed_current);
        assert_eq!(queue.current().expect("current").id.native_id, "3");
        queue.remove(first.queue_id).expect("remove first");
        assert_eq!(queue.current().expect("current").id.native_id, "3");
    }

    #[test]
    fn insert_many_preserves_order_and_current_identity() {
        let queue = queue();
        queue.play_now(track("1")).expect("play first");
        let items = queue
            .insert_many(vec![track("2"), track("3")], None)
            .expect("insert batch");
        assert_eq!(items.len(), 2);
        assert_eq!(
            queue
                .snapshot()
                .items
                .iter()
                .map(|item| item.track.id.native_id.as_str())
                .collect::<Vec<_>>(),
            vec!["1", "2", "3"]
        );
        assert_eq!(queue.current().expect("current").id.native_id, "1");

        queue
            .insert_many(vec![track("4")], Some(0))
            .expect("insert batch before current");
        assert_eq!(queue.current().expect("current").id.native_id, "1");
        assert_eq!(
            queue
                .snapshot()
                .items
                .iter()
                .map(|item| item.track.id.native_id.as_str())
                .collect::<Vec<_>>(),
            vec!["4", "1", "2", "3"]
        );
    }

    #[test]
    fn sequential_loop_and_repeat_one_follow_explicit_boundaries() {
        let queue = queue();
        queue.play_now(track("1")).expect("play first");
        queue.insert(track("2"), None).expect("insert second");
        assert_eq!(
            queue.next().expect("next").expect("track").id.native_id,
            "2"
        );
        assert!(queue.next().expect("sequential end").is_none());
        queue.set_mode(PlaybackMode::Loop).expect("loop");
        assert_eq!(
            queue
                .next()
                .expect("loop next")
                .expect("track")
                .id
                .native_id,
            "1"
        );
        assert_eq!(
            queue
                .previous()
                .expect("loop previous")
                .expect("track")
                .id
                .native_id,
            "2"
        );
        queue.set_mode(PlaybackMode::RepeatOne).expect("repeat one");
        assert_eq!(
            queue.next().expect("repeat").expect("track").id.native_id,
            "2"
        );
    }

    #[test]
    fn shuffle_previous_uses_queue_id_history() {
        let queue = queue();
        queue.play_now(track("1")).expect("play first");
        queue.insert(track("2"), None).expect("insert second");
        queue.insert(track("3"), None).expect("insert third");
        queue.set_mode(PlaybackMode::Shuffle).expect("shuffle");
        let next = queue.next().expect("shuffle next").expect("next track");
        assert_ne!(next.id.native_id, "1");
        let previous = queue
            .previous()
            .expect("shuffle previous")
            .expect("previous track");
        assert_eq!(previous.id.native_id, "1");
    }

    #[test]
    fn restores_items_mode_position_and_monotonic_ids() {
        let database = Arc::new(Database::in_memory().expect("in-memory database"));
        let store = Arc::new(PlaybackQueueStore::new(database));
        let queue = PlaybackQueue::restore(Arc::clone(&store)).expect("restore empty");
        queue.play_now(track("1")).expect("play");
        queue.set_mode(PlaybackMode::Loop).expect("mode");
        queue.set_position(1_234).expect("position");

        let restored = PlaybackQueue::restore(store).expect("restore saved");
        let snapshot = restored.snapshot();
        assert_eq!(snapshot.items.len(), 1);
        assert_eq!(snapshot.current_index, Some(0));
        assert_eq!(snapshot.mode, PlaybackMode::Loop);
        assert_eq!(snapshot.position_ms, 1_234);
        let inserted = restored
            .insert(track("2"), None)
            .expect("insert after restore");
        assert!(inserted.queue_id > snapshot.items[0].queue_id);
    }

    #[test]
    fn navigation_without_a_current_item_starts_at_the_queue_boundaries() {
        let next_queue = queue();
        next_queue.insert(track("1"), None).expect("insert first");
        next_queue.insert(track("2"), None).expect("insert second");
        assert_eq!(
            next_queue
                .next()
                .expect("next")
                .expect("first")
                .id
                .native_id,
            "1"
        );

        let previous_queue = queue();
        previous_queue
            .insert(track("1"), None)
            .expect("insert first");
        previous_queue
            .insert(track("2"), None)
            .expect("insert second");
        assert_eq!(
            previous_queue
                .previous()
                .expect("previous")
                .expect("last")
                .id
                .native_id,
            "2"
        );
    }

    #[test]
    fn returned_snapshots_include_the_persisted_revision() {
        let queue = queue();
        let first = queue.play_now(track("1")).expect("play first");
        let inserted = queue.insert(track("2"), None).expect("insert second");
        let reordered = queue.reorder(inserted.queue_id, 0).expect("reorder");
        assert_eq!(reordered, queue.snapshot());
        let mode = queue.set_mode(PlaybackMode::Loop).expect("set mode");
        assert_eq!(mode, queue.snapshot());
        let removed = queue.remove(inserted.queue_id).expect("remove");
        assert_eq!(removed.snapshot, queue.snapshot());
        assert_eq!(queue.current().expect("current").id, first.id);
    }

    #[test]
    fn plays_by_queue_identity_and_clears_without_reusing_ids() {
        let queue = queue();
        let first = queue.insert(track("1"), None).expect("insert first");
        let second = queue.insert(track("2"), None).expect("insert second");
        assert_eq!(
            queue.play(second.queue_id).expect("play second").id,
            second.track.id
        );
        assert_eq!(queue.snapshot().current_index, Some(1));
        let cleared = queue.clear().expect("clear");
        assert!(cleared.items.is_empty());
        assert_eq!(cleared.current_index, None);
        let third = queue.insert(track("3"), None).expect("insert third");
        assert!(third.queue_id > first.queue_id);
        assert!(third.queue_id > second.queue_id);
    }

    #[test]
    fn queue_events_publish_only_persisted_structural_changes() {
        let queue = queue();
        let events = Arc::new(Mutex::new(Vec::new()));
        let event_copy = Arc::clone(&events);
        queue.set_event_sink(Arc::new(move |event| {
            event_copy
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(event);
        }));

        let first = queue.insert(track("1"), None).expect("insert first");
        queue.set_position(400).expect("save position");
        queue.set_mode(PlaybackMode::Sequential).expect("same mode");
        queue.reorder(first.queue_id, 0).expect("same order");
        assert_eq!(events.lock().expect("events").len(), 1);

        queue.play_now(track("2")).expect("play second");
        let snapshot = queue.snapshot();
        let events = events.lock().expect("events");
        assert_eq!(events.len(), 2);
        assert!(events
            .iter()
            .map(|event| event.version)
            .is_sorted_by(|left, right| left < right));
        let event = events.last().expect("queue event");
        assert_eq!(event.version, snapshot.revision);
        assert_eq!(event.payload.revision, snapshot.revision);
        assert_eq!(event.payload.current_index, snapshot.current_index);
        assert_eq!(
            event.payload.item_ids,
            snapshot
                .items
                .iter()
                .map(|item| item.queue_id)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn shuffle_prefetch_candidate_is_the_track_played_by_next() {
        let queue = queue();
        queue.play_now(track("1")).expect("play first");
        queue.insert(track("2"), None).expect("insert second");
        queue.insert(track("3"), None).expect("insert third");
        queue.set_mode(PlaybackMode::Shuffle).expect("shuffle");
        let prepared = queue.prepare_next().expect("prepare next");
        let next = queue.next().expect("next").expect("next track");
        assert_eq!(prepared.id, next.id);
    }

    #[test]
    fn repeated_shuffle_preparation_keeps_the_same_candidate() {
        let queue = queue();
        queue.play_now(track("1")).expect("play first");
        queue.insert(track("2"), None).expect("insert second");
        queue.insert(track("3"), None).expect("insert third");
        queue.set_mode(PlaybackMode::Shuffle).expect("shuffle");
        let prepared = queue.prepare_next().expect("prepare next");
        for _ in 0..8 {
            assert_eq!(queue.prepare_next().expect("prepare again").id, prepared.id);
        }
        assert_eq!(queue.next().expect("next").expect("track").id, prepared.id);
    }

    #[test]
    fn shuffle_queue_mutations_invalidate_the_prepared_candidate() {
        let queue = queue();
        queue.play_now(track("1")).expect("play first");
        queue.insert(track("2"), None).expect("insert second");
        queue.insert(track("3"), None).expect("insert third");
        queue.set_mode(PlaybackMode::Shuffle).expect("shuffle");
        queue.prepare_next().expect("prepare next");
        let inserted = queue.insert(track("4"), Some(1)).expect("insert new next");
        assert!(queue
            .state
            .lock()
            .expect("queue state")
            .prepared_next
            .is_none());
        queue.prepare_next().expect("prepare again");
        queue.reorder(inserted.queue_id, 3).expect("move candidate");
        assert!(queue
            .state
            .lock()
            .expect("queue state")
            .prepared_next
            .is_none());
    }
}
