//! The priority of the thread that makes the sound.
//!
//! An ordinary thread may have to wait behind the host's other work, on macOS
//! even on an efficiency core. If the system refuses, it stays an ordinary one.

/// Asks the system to run this thread like one of the host's audio threads.
#[cfg(target_os = "macos")]
pub fn raise() {
    use libc::{
        KERN_SUCCESS, THREAD_TIME_CONSTRAINT_POLICY, THREAD_TIME_CONSTRAINT_POLICY_COUNT,
        pthread_mach_thread_np, pthread_self, qos_class_t, thread_policy_set,
        thread_time_constraint_policy_data_t,
    };
    // SAFETY: the structures are plain numbers, valid for the calls, and only
    // the calling thread's own policy changes.
    #[allow(deprecated)] // In favour of a crate that has only these bindings.
    unsafe {
        let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
        libc::mach_timebase_info(&raw mut base);
        let ticks = |micros: u64| {
            (micros * 1000 * u64::from(base.denom) / u64::from(base.numer.max(1))) as u32
        };
        let mut policy = thread_time_constraint_policy_data_t {
            period: ticks(2_900),
            computation: ticks(700),
            constraint: ticks(2_900),
            preemptible: 1,
        };
        let done = thread_policy_set(
            pthread_mach_thread_np(pthread_self()),
            THREAD_TIME_CONSTRAINT_POLICY as _,
            (&raw mut policy).cast(),
            THREAD_TIME_CONSTRAINT_POLICY_COUNT,
        );
        if done != KERN_SUCCESS {
            libc::pthread_set_qos_class_self_np(qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
        }
    }
}

/// Asks the system to run this thread like one of the host's audio threads.
#[cfg(target_os = "windows")]
pub fn raise() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
    };
    // SAFETY: the handle stands for the calling thread and needs no closing.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
}

/// Asks the system to run this thread like one of the host's audio threads.
#[cfg(target_os = "linux")]
pub fn raise() {
    // SAFETY: `param` is valid for the call, and 0 stands for this thread.
    unsafe {
        let mut param: libc::sched_param = std::mem::zeroed();
        param.sched_priority = libc::sched_get_priority_min(libc::SCHED_RR);
        libc::sched_setscheduler(
            0,
            libc::SCHED_RR | libc::SCHED_RESET_ON_FORK,
            &raw const param,
        );
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub fn raise() {}
