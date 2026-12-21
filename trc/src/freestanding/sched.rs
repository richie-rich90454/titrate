//! Round-robin task scheduling over opaque task contexts.
//!
//! The scheduler does not know what a task is: a context is any `Copy` value,
//! typically a saved stack pointer or a pointer to a task control block. It
//! only tracks which slots are occupied and which one runs next, so the whole
//! policy is testable on the host without a CPU context switch.

/// Handle to a task. The number is the task's slot and is reused after exit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct TaskId(u16);

impl TaskId {
    /// Slot index backing this task.
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// Raw slot number.
    pub const fn raw(self) -> u16 {
        self.0
    }
}

/// Why a scheduling request failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SchedError {
    /// Every slot already holds a task.
    Capacity,
    /// No task with that id is alive.
    UnknownTask,
}

/// One runnable task.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Task<C: Copy> {
    id: TaskId,
    context: C,
}

/// A fixed-capacity round-robin scheduler.
#[derive(Clone, Debug)]
pub struct Scheduler<C: Copy, const N: usize> {
    tasks: [Option<Task<C>>; N],
    current: Option<TaskId>,
    cursor: usize,
}

impl<C: Copy, const N: usize> Scheduler<C, N> {
    /// An empty scheduler.
    pub const fn new() -> Self {
        Self {
            tasks: [None; N],
            current: None,
            cursor: N.wrapping_sub(1),
        }
    }

    /// Number of live tasks.
    pub fn len(&self) -> usize {
        self.tasks.iter().filter(|slot| slot.is_some()).count()
    }

    /// Whether no task is live.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The running task, if any.
    pub fn current(&self) -> Option<TaskId> {
        self.current
    }

    /// Context of a live task.
    pub fn context(&self, id: TaskId) -> Option<C> {
        self.slot(id).map(|task| task.context)
    }

    fn slot(&self, id: TaskId) -> Option<&Task<C>> {
        self.tasks
            .get(id.index())?
            .as_ref()
            .filter(|task| task.id == id)
    }

    /// Add a task in the first free slot.
    pub fn spawn(&mut self, context: C) -> Result<TaskId, SchedError> {
        let index = self
            .tasks
            .iter()
            .position(|slot| slot.is_none())
            .ok_or(SchedError::Capacity)?;
        let id = TaskId(index as u16);
        self.tasks[index] = Some(Task { id, context });
        Ok(id)
    }

    /// Index of the next live slot strictly after `start`, wrapping once.
    fn next_slot(&self, start: usize) -> Option<usize> {
        if N == 0 {
            return None;
        }
        for step in 1..=N {
            let index = (start + step) % N;
            if self.tasks[index].is_some() {
                return Some(index);
            }
        }
        None
    }

    /// Switch to the next ready task and return it.
    ///
    /// With no current task the scan starts at slot zero; otherwise it starts
    /// after the running task. Returns `None` when nothing is runnable.
    pub fn yield_now(&mut self) -> Option<TaskId> {
        let start = self.current.map_or(self.cursor, TaskId::index);
        let next = self.next_slot(start)?;
        self.current = Some(TaskId(next as u16));
        self.cursor = next;
        Some(TaskId(next as u16))
    }

    /// Remove the running task and switch to the next ready one.
    ///
    /// Returns the next running task, or `None` when the last task exited.
    pub fn exit_current(&mut self) -> Option<TaskId> {
        let current = self.current?;
        self.tasks[current.index()] = None;
        self.current = None;
        let next = self.next_slot(current.index())?;
        self.current = Some(TaskId(next as u16));
        self.cursor = next;
        Some(TaskId(next as u16))
    }
}

impl<C: Copy, const N: usize> Default for Scheduler<C, N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestScheduler = Scheduler<u32, 4>;

    #[test]
    fn spawn_assigns_slots_in_order() {
        let mut scheduler = TestScheduler::new();
        assert!(scheduler.is_empty());
        let a = scheduler.spawn(10).unwrap();
        let b = scheduler.spawn(20).unwrap();
        assert_eq!((a.raw(), b.raw()), (0, 1));
        assert_eq!(scheduler.len(), 2);
        assert_eq!(scheduler.context(a), Some(10));
        assert_eq!(scheduler.context(b), Some(20));
        assert_eq!(scheduler.current(), None);
    }

    #[test]
    fn yield_cycles_through_tasks_round_robin() {
        let mut scheduler = TestScheduler::new();
        for context in [1, 2, 3] {
            scheduler.spawn(context).unwrap();
        }
        let order: [TaskId; 5] = [
            scheduler.yield_now().unwrap(),
            scheduler.yield_now().unwrap(),
            scheduler.yield_now().unwrap(),
            scheduler.yield_now().unwrap(),
            scheduler.yield_now().unwrap(),
        ];
        assert_eq!(
            order.map(TaskId::raw),
            [0, 1, 2, 0, 1],
            "round robin must wrap after the last slot"
        );
        assert_eq!(scheduler.current(), Some(order[4]));
    }

    #[test]
    fn yielding_with_no_tasks_is_none() {
        let mut scheduler = TestScheduler::new();
        assert_eq!(scheduler.yield_now(), None);
        assert_eq!(scheduler.current(), None);
    }

    #[test]
    fn exit_removes_the_task_and_picks_the_next() {
        let mut scheduler = TestScheduler::new();
        scheduler.spawn(1).unwrap();
        scheduler.spawn(2).unwrap();
        scheduler.spawn(3).unwrap();
        assert_eq!(scheduler.yield_now().unwrap().raw(), 0);

        assert_eq!(scheduler.exit_current().unwrap().raw(), 1);
        assert_eq!(scheduler.len(), 2);
        // The exited slot is free and gets reused.
        assert_eq!(scheduler.spawn(4).unwrap().raw(), 0);
        assert_eq!(scheduler.context(TaskId(0)), Some(4));
    }

    #[test]
    fn exiting_every_task_empties_the_scheduler() {
        let mut scheduler = TestScheduler::new();
        scheduler.spawn(1).unwrap();
        scheduler.yield_now();
        assert_eq!(scheduler.exit_current(), None);
        assert!(scheduler.is_empty());
        assert_eq!(scheduler.current(), None);
        // Exiting with nothing running is a no-op.
        assert_eq!(scheduler.exit_current(), None);
    }

    #[test]
    fn capacity_is_enforced_and_reported() {
        let mut scheduler = TestScheduler::new();
        for context in 0..4 {
            scheduler.spawn(context).unwrap();
        }
        assert_eq!(scheduler.spawn(99), Err(SchedError::Capacity));
        assert_eq!(scheduler.len(), 4);
        // Freeing a slot makes room again.
        scheduler.yield_now();
        scheduler.exit_current();
        assert!(scheduler.spawn(5).is_ok());
    }

    #[test]
    fn one_task_yields_to_itself() {
        let mut scheduler = Scheduler::<u8, 1>::new();
        let only = scheduler.spawn(7).unwrap();
        assert_eq!(scheduler.yield_now(), Some(only));
        assert_eq!(scheduler.yield_now(), Some(only));
        assert_eq!(scheduler.exit_current(), None);
        assert!(scheduler.is_empty());
    }
}
