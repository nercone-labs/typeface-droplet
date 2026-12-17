use android::{Capability, ProcessCapabilities};

use crate::DropletError;

/// The privilege the engine runs with: root (uid 0) with the capabilities it uses.
pub struct RootAccess;

impl RootAccess {
    /// The capabilities the engine uses. Running as uid 0 does not imply them: a root manager
    /// can drop them (the "Restrict" policy of Magisk drops every one, and KernelSU's App Profile
    /// grants them one by one).
    pub const CAPABILITIES: [Capability; 6] = [
        // Copies in skeletons keep the owners of the originals.
        Capability::CHOWN,
        // Configurations and fonts are read from the private directory of the application.
        Capability::DAC_READ_SEARCH,
        // Processes of other users are restarted.
        Capability::KILL,
        // `/proc` is mounted with `hidepid`, and shows init only with it.
        Capability::SYS_PTRACE,
        // Mounts and mount namespaces.
        Capability::SYS_ADMIN,
        // Entering the mount namespace of init: `setns` asks for it besides SYS_ADMIN.
        Capability::SYS_CHROOT,
    ];

    /// The effective user ID of the engine, or `u32::MAX` on systems other than Linux and Android.
    pub fn uid() -> u32 {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        return rustix::process::geteuid().as_raw();
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        return u32::MAX;
    }

    pub fn is_root() -> bool {
        RootAccess::uid() == 0
    }

    /// Requires running as root (uid 0) with every capability in `RootAccess::CAPABILITIES`.
    pub fn require() -> Result<(), DropletError> {
        let uid = RootAccess::uid();
        if uid != 0 {
            return Err(DropletError::Refused(format!("the engine must run as root (uid 0), not uid {uid}")));
        }
        let capabilities = ProcessCapabilities::current().map_err(|error| DropletError::io("read the capabilities of the engine", error))?;
        let missing: Vec<Capability> = RootAccess::CAPABILITIES.into_iter().filter(|capability| !capabilities.effective.contains(*capability)).collect();
        if missing.is_empty() { Ok(()) } else { Err(DropletError::Restricted(missing)) }
    }
}
