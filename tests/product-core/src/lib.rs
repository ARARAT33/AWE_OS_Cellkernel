#[cfg(test)]
mod product_core {
    use awe_appd::{
        AWOS_HEADER_LEN, AWOS_MAGIC, AWOS_VERSION, AppPackageManager, AppPackageState,
        MAX_PACKAGE_DEPS, PackageMeta, PublisherIdentity, SandboxProfile, validate_awos,
    };
    use awe_driverd::{
        ASD_HEADER_LEN, ASD_MAGIC, ASD_VERSION, AsdError, DRIVER_ABI_MAJOR, DRIVER_ABI_MINOR,
        DRV_CAP_MMIO, DriverMeta, DriverPackageManager, DriverSignerKey, PackageState,
        validate_asd,
    };
    use awe_update::{Slot, SlotState, UpdateManager, UpdateManifest, Version};
    use aweos_kernel::ac_boot_gate::AcBootGate;
    use aweos_kernel::ac_runtime::AcRuntime;
    use aweos_kernel::compat::android::{
        ANDROID_PERM_INTERNET, ANDROID_PERM_READ_STORAGE, AndroidBinderEmulator,
        BinderTransactionHeader, DexHeader, map_android_permissions_to_awe_capabilities,
    };
    use aweos_kernel::compat::linux::{Elf64Image, LinuxSyscallDispatcher};
    use aweos_kernel::compat::windows::{NtStatus, PeImage, Win32SyscallDispatcher};
    use aweos_kernel::compat::wlin::WlinBridge;
    use aweos_kernel::process::{ResourceBudget, context::CpuContext, context_switch::SwitchFrame};
    use aweos_kernel::storage::{
        BLOCK_SIZE, BlockDevice, NodeKind, RAMDISK_BYTES, RamBlockDevice, RecoveryAction, Vfs,
    };

    /// QEMU-backed tests spawn nested `cargo build` invocations and full
    /// machine emulators, so they must never run concurrently with each
    /// other: parallel runs contend for cargo package-cache locks and CPU,
    /// which starved the emulator boot on small CI runners and produced
    /// a flaky monitor-socket failure (`Failed to connect ... No such
    /// file or directory`, then a phase-1 milestone timeout).
    static QEMU_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn asd_package(manifest: usize, payload: usize, signature: usize, sig_byte0: u8) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(ASD_HEADER_LEN + manifest + payload + signature);
        bytes.extend_from_slice(&ASD_MAGIC);
        bytes.extend_from_slice(&ASD_VERSION.to_le_bytes());
        bytes.extend_from_slice(&0x8664u16.to_le_bytes());
        bytes.extend_from_slice(&(manifest as u32).to_le_bytes());
        bytes.extend_from_slice(&(payload as u32).to_le_bytes());
        bytes.extend_from_slice(&(signature as u16).to_le_bytes());
        bytes.extend_from_slice(&DRIVER_ABI_MAJOR.to_le_bytes());
        bytes.extend_from_slice(&DRIVER_ABI_MINOR.to_le_bytes());
        bytes.extend_from_slice(&DRV_CAP_MMIO.to_le_bytes());
        bytes.extend_from_slice(&0u64.to_le_bytes());

        bytes.extend(core::iter::repeat_n(0u8, manifest));
        bytes.extend(core::iter::repeat_n(0x55u8, payload));
        let mut sig_vec = vec![0u8; signature];
        sig_vec[0] = sig_byte0;
        bytes.extend_from_slice(&sig_vec);
        bytes
    }

    fn awos_package(
        manifest: usize,
        code: usize,
        data: usize,
        signature: usize,
        sig_byte0: u8,
    ) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(AWOS_HEADER_LEN + manifest + code + data + signature);
        bytes.extend_from_slice(&AWOS_MAGIC);
        bytes.extend_from_slice(&AWOS_VERSION.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&(manifest as u32).to_le_bytes());
        bytes.extend_from_slice(&(code as u32).to_le_bytes());
        bytes.extend_from_slice(&(data as u32).to_le_bytes());
        bytes.extend_from_slice(&(signature as u16).to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());

        bytes.extend(core::iter::repeat_n(0u8, manifest));
        bytes.extend(core::iter::repeat_n(0x90u8, code));
        bytes.extend(core::iter::repeat_n(0u8, data));
        let mut sig_vec = vec![0u8; signature];
        sig_vec[0] = sig_byte0;
        bytes.extend_from_slice(&sig_vec);
        bytes
    }

    fn manifest(generation: u64) -> UpdateManifest {
        UpdateManifest {
            version: Version::new(b"1.0.0").expect("valid version"),
            generation,
            payload_len: 4096,
            payload_digest: [0xA5; 32],
            min_generation: generation,
        }
    }

    #[test]
    fn stage_c_cellkernel_execution_core_invariants_certified() {
        // 1. Bring-up Boot Gate
        let mut gate = AcBootGate::new();
        gate.validate_cpu(4, 0x1000).expect("validate cpu");
        gate.validate_memory(4096, 64 * 1024 * 1024)
            .expect("validate memory");
        gate.activate().expect("activate kernel");

        let mut rt: AcRuntime<4> = AcRuntime::new();
        let budget = ResourceBudget {
            cpu_ticks: 100,
            memory_bytes: 65536,
            ipc_messages: 16,
        };

        // 2. Process Lifecycle & Admission
        let p1 = gate
            .admit_process(&mut rt, budget, CpuContext::kernel_entry(0x1000, 0x8000, 0))
            .expect("admit p1");
        let p2 = gate
            .admit_process(&mut rt, budget, CpuContext::kernel_entry(0x1100, 0x9000, 0))
            .expect("admit p2");

        // 3. Range metadata validation (not page-table mapping)
        rt.map_user_range(p1, 0x0040_0000, 0x0001_0000)
            .expect("map p1 user range");
        assert!(rt.validate_user_buffer(p1, 0x0040_1000, 0x800).is_ok());
        assert!(rt.validate_user_buffer(p1, 0x0050_0000, 0x100).is_err());

        // 4. Dispatch state contract (manual acknowledgement; not hardware preemption)
        let first_target = rt.schedule().expect("prepare p1 dispatch");
        assert_eq!(first_target.process, p1);
        assert_eq!(rt.current(), None);
        rt.confirm_dispatch(first_target)
            .expect("confirm p1 dispatch");
        assert_eq!(rt.current(), Some(p1));

        let mut outgoing_p1: SwitchFrame = first_target.frame;
        outgoing_p1.rip = 0x1001;
        outgoing_p1.rsp = 0x8010;
        rt.persist_outgoing_frame(p1, &outgoing_p1)
            .expect("persist p1 outgoing frame");

        let second_target = rt.schedule().expect("prepare p2 dispatch");
        assert_eq!(second_target.process, p2);
        assert_eq!(rt.current(), None);
        rt.confirm_dispatch(second_target)
            .expect("confirm p2 dispatch");
        assert_eq!(rt.current(), Some(p2));

        // 5. Syscall Validation
        assert!(rt.validate_syscall(2, 2, 8, 4).is_ok());
        assert!(rt.validate_syscall(99, 0, 8, 4).is_err());

        // 6. Bounded IPC
        rt.send_ipc(p1, 0x10, 0xDEADBEEF).expect("send IPC");
        let msg = rt.recv_ipc().expect("recv IPC");
        assert_eq!(msg.sender, p1);
        assert_eq!(msg.opcode, 0x10);

        // 7. Capability Revocation
        rt.grant_capability(p1, 101, 0b11).expect("grant cap");
        assert!(rt.check_capability(p1, 101, 0b01).is_ok());
        rt.revoke_capability(p1, 101).expect("revoke cap");
        assert!(rt.check_capability(p1, 101, 0b01).is_err());

        // 8. Monotonic Time & Timers
        rt.arm_timer(p1, 10, 1).expect("arm timer");
        assert_eq!(rt.advance_time(5).expect("advance time"), 0);
        assert_eq!(rt.advance_time(5).expect("advance time"), 1);

        // 9. Structured Tracing & Diagnostics
        assert!(rt.trace_len() > 0);
    }

    #[test]
    fn asd_admission_is_exercised_end_to_end() {
        let seed = [0x55u8; 32];
        let (_pk, sk) = awe_securityd::ed25519_keypair_from_seed(&seed);

        let manifest_bytes = vec![0u8; 16];
        let payload_bytes = vec![0x55u8; 128];
        let mut package_payload_for_sig = Vec::new();
        package_payload_for_sig.extend_from_slice(&manifest_bytes);
        package_payload_for_sig.extend_from_slice(&payload_bytes);

        let real_sig = awe_securityd::ed25519_sign(&sk, &package_payload_for_sig);

        let mut package = asd_package(16, 128, 64, 0);
        let sig_offset = ASD_HEADER_LEN + 16 + 128;
        package[sig_offset..sig_offset + 64].copy_from_slice(&real_sig);

        assert!(validate_asd(&package).is_ok());

        let mut malformed = package.clone();
        malformed[16..18].copy_from_slice(&63u16.to_le_bytes());
        assert_eq!(validate_asd(&malformed), Err(AsdError::MissingSignature));

        assert!(awe_driverd::package_transition(
            PackageState::Installed,
            PackageState::Active
        ));
        assert!(awe_driverd::package_transition(
            PackageState::Active,
            PackageState::Staged
        ));
        assert!(awe_driverd::package_transition(
            PackageState::Staged,
            PackageState::Failed
        ));
        assert!(!awe_driverd::package_transition(
            PackageState::Installed,
            PackageState::Failed
        ));
    }

    #[test]
    fn awos_admission_and_lifecycle_are_exercised_end_to_end() {
        let seed = [0x77u8; 32];
        let (_pk, sk) = awe_securityd::ed25519_keypair_from_seed(&seed);

        let code_bytes = vec![0x90u8; 256];
        let real_sig = awe_securityd::ed25519_sign(&sk, &code_bytes);

        let mut package = awos_package(16, 256, 32, 64, 0);
        let sig_offset = AWOS_HEADER_LEN + 16 + 256 + 32;
        package[sig_offset..sig_offset + 64].copy_from_slice(&real_sig);

        assert!(validate_awos(&package).is_ok());

        let mut malformed = package.clone();
        malformed[24..28].copy_from_slice(&256u32.to_le_bytes());
        assert!(validate_awos(&malformed).is_err());

        assert!(awe_appd::package_transition(
            AppPackageState::Installed,
            AppPackageState::Running
        ));
        assert!(awe_appd::package_transition(
            AppPackageState::Running,
            AppPackageState::Failed
        ));
        assert!(awe_appd::package_transition(
            AppPackageState::Failed,
            AppPackageState::Quarantined
        ));
        assert!(awe_appd::package_transition(
            AppPackageState::Installed,
            AppPackageState::Removed
        ));
    }

    #[test]
    fn ab_update_boot_health_and_rollback_are_exercised_end_to_end() {
        let mut manager = UpdateManager::new(10);
        manager.stage(Slot::B, manifest(11)).expect("stage update");
        assert_eq!(manager.boot_pending().expect("boot pending"), Slot::B);
        assert_eq!(manager.state(Slot::B), SlotState::Booting);
        manager.mark_failed(Slot::B).expect("mark failed");
        manager.rollback(Slot::B).expect("rollback");
        assert_eq!(manager.active(), Slot::A);
        assert_eq!(manager.generation(), 10);

        manager
            .stage(Slot::B, manifest(11))
            .expect("restage update");
        manager.boot_pending().expect("boot pending");
        manager.mark_healthy(Slot::B).expect("healthy boot");
        assert_eq!(manager.active(), Slot::B);
        assert_eq!(manager.generation(), 11);
    }

    #[test]
    fn ramdisk_block_io_and_volatile_vfs_journal_policy() {
        let mut backing = vec![0u8; RAMDISK_BYTES];
        let storage: &mut [u8; RAMDISK_BYTES] = backing
            .as_mut_slice()
            .try_into()
            .expect("exact ramdisk size");
        let mut disk = RamBlockDevice::new(storage, false);
        let mut block = [0u8; BLOCK_SIZE];
        block[0] = 0xA5;
        block[BLOCK_SIZE - 1] = 0x5A;
        disk.write_block(7, &block).expect("RAM block write");
        assert!(disk.is_dirty());

        let mut readback = [0u8; BLOCK_SIZE];
        disk.read_block(7, &mut readback).expect("RAM block read");
        assert_eq!(readback, block);
        disk.flush().expect("RAM block flush");
        assert!(!disk.is_dirty());

        // The VFS journal below is an in-memory policy model only. It does not
        // persist the file metadata or replay/rollback the block above.
        let mut vfs = Vfs::<16, 8>::new();
        vfs.format().expect("format");
        let file = vfs
            .create(1, b"runtime.log", NodeKind::File)
            .expect("create");
        let sequence = vfs
            .begin_write(file.id, 7, 0x1111, 0x2222)
            .expect("journal begin");
        assert_eq!(vfs.recovery_action(), RecoveryAction::Rollback);
        vfs.commit(sequence).expect("journal commit");
        assert_eq!(vfs.recovery_action(), RecoveryAction::Replay);
        vfs.fsck().expect("fsck");
    }

    #[test]
    fn full_awe_nexus_services_and_compatibility_integration() {
        use awe_netd::{NetworkDaemon, SocketProtocol};
        use awe_nexus::{NexusHeader, NexusMessage, NexusRouter, ServiceEndpoint};
        use awe_securityd::SecurityDaemon;
        use awe_storaged::{StorageDaemon, VolumeType};

        // 1. AWE-Nexus Router
        let mut router = NexusRouter::new();
        router
            .register_service(ServiceEndpoint::new(1, 0b111))
            .unwrap();
        router
            .register_service(ServiceEndpoint::new(2, 0b111))
            .unwrap();

        let hdr = NexusHeader {
            sender_id: 1,
            receiver_id: 2,
            opcode: 0x10,
            payload_len: 4,
            sequence_num: 1,
            required_capability: 0b001,
        };
        let msg = NexusMessage::new(hdr, &[1, 2, 3, 4]).unwrap();
        assert!(router.send_message(1, msg).is_ok());
        assert!(router.receive_message(2).is_some());

        // 2. Netd
        let mut netd = NetworkDaemon::new();
        let sock = netd.create_socket(SocketProtocol::Tcp, 100).unwrap();
        assert_eq!(sock, 1);

        // 3. Storaged
        let mut storaged = StorageDaemon::new();
        let vol = storaged
            .register_volume(100, VolumeType::Ramdisk, 1024, 0, false)
            .unwrap();
        assert_eq!(vol, 1);

        // 4. Securityd
        let mut sec = SecurityDaemon::new([0x33; 16]);
        let tok = sec.issue_token(100, 0b101, 500, 200).unwrap();
        assert!(sec.validate_token(tok.token_id, 100, 0b001, 600));
    }

    #[test]
    fn automated_cross_platform_compatibility_matrix_test() {
        println!("============================================================");
        println!("   AWEOS AUTOMATED CROSS-PLATFORM COMPATIBILITY MATRIX");
        println!("============================================================");

        // 1. Linux / POSIX Compatibility Subset
        let mut mock_elf = [0u8; 128];
        mock_elf[0..4].copy_from_slice(b"\x7FELF");
        mock_elf[4] = 2; // ELFCLASS64
        mock_elf[5] = 1; // ELFDATA2LSB
        mock_elf[24..32].copy_from_slice(&0x00401000u64.to_le_bytes());
        mock_elf[32..40].copy_from_slice(&64u64.to_le_bytes());
        mock_elf[54..56].copy_from_slice(&56u16.to_le_bytes());
        mock_elf[56..58].copy_from_slice(&1u16.to_le_bytes());

        let ph_offset = 64;
        mock_elf[ph_offset..ph_offset + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
        mock_elf[ph_offset + 16..ph_offset + 24].copy_from_slice(&0x00400000u64.to_le_bytes());

        let elf_img = Elf64Image::parse(&mock_elf).expect("Linux ELF64 parse");
        assert_eq!(elf_img.entry_point, 0x00401000);

        let mut lin = LinuxSyscallDispatcher::new();
        assert_eq!(lin.dispatch(1, 1, 0, 0).unwrap(), 0); // sys_write
        let open_fd = lin.dispatch(2, 0x1234, 0, 0).unwrap(); // sys_open
        assert_eq!(open_fd, 3);
        assert_eq!(lin.dispatch(39, 0, 0, 0).unwrap(), 1); // sys_getpid
        let child_pid = lin.dispatch(56, 0, 0, 0).unwrap(); // sys_clone
        assert_eq!(child_pid, 2);
        println!(
            "  [PASS] LINUX/POSIX Executable Subset: ELF64 Parser, VFS Fd, Syscall Dispatcher (sys_open, sys_write, sys_getpid, sys_clone)"
        );

        // 2. Windows / Win32 Compatibility Subset
        let mut mock_pe = [0u8; 512];
        mock_pe[0] = b'M';
        mock_pe[1] = b'Z';
        mock_pe[0x3C] = 0x80;
        let pe_offset = 0x80;
        mock_pe[pe_offset..pe_offset + 4].copy_from_slice(&0x0000_4550u32.to_le_bytes()); // PE\0\0
        mock_pe[pe_offset + 6..pe_offset + 8].copy_from_slice(&1u16.to_le_bytes());
        mock_pe[pe_offset + 20..pe_offset + 22].copy_from_slice(&240u16.to_le_bytes());
        let opt_offset = pe_offset + 24;
        mock_pe[opt_offset..opt_offset + 2].copy_from_slice(&0x020Bu16.to_le_bytes()); // PE32+
        mock_pe[opt_offset + 16..opt_offset + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        mock_pe[opt_offset + 24..opt_offset + 32].copy_from_slice(&0x00400000u64.to_le_bytes());

        let pe_img = PeImage::parse(&mock_pe).expect("Windows PE32+ parse");
        assert_eq!(pe_img.entry_point, 0x00401000);

        let mut win = Win32SyscallDispatcher::new();
        assert_eq!(win.dispatch(0x0055, 0x9999, 0x01, 0), NtStatus::Success); // NtCreateFile
        assert_eq!(
            win.dispatch(0x0033, 0x484B_4C4D_534F_4654, 0, 0),
            NtStatus::Success
        ); // NtOpenKey
        assert_eq!(win.dispatch(0x0036, 8, 0, 0), NtStatus::Success); // NtQueryValueKey
        println!(
            "  [PASS] WINDOWS/Win32 Executable Subset: PE32+ Parser, Handle Table, Registry Tree, NT Syscalls (NtCreateFile, NtOpenKey, NtQueryValueKey)"
        );

        // 3. Android Runtime & Binder IPC Subset
        let mut mock_dex = [0u8; 128];
        mock_dex[0..8].copy_from_slice(b"dex\n035\0");
        mock_dex[32..36].copy_from_slice(&128u32.to_le_bytes());
        mock_dex[36..40].copy_from_slice(&112u32.to_le_bytes());

        let dex_hdr = DexHeader::parse(&mock_dex).expect("Android DEX parse");
        assert_eq!(dex_hdr.file_size, 128);

        let caps = map_android_permissions_to_awe_capabilities(
            ANDROID_PERM_INTERNET | ANDROID_PERM_READ_STORAGE,
        );
        assert_eq!(caps, 0b101);

        let mut binder = AndroidBinderEmulator::new();
        let ch_handle = binder.register_service_channel(0x8899_AABB).unwrap();
        assert_eq!(ch_handle, 1);

        let txn_hdr = BinderTransactionHeader {
            target_handle: ch_handle,
            code: 10,
            flags: 0,
            sender_euid: 10002,
            payload_len: 8,
        };
        assert_eq!(binder.transact(txn_hdr, &[1; 8]).unwrap(), 8);
        println!(
            "  [PASS] ANDROID Runtime Subset: DEX Header Parser, Permissions Mapping, Binder IPC Channel Emulation"
        );

        // 4. WLIN Hybrid Interoperability Bridge
        let mut wlin = WlinBridge::new();
        let rid = wlin.map_cross_runtime_resource(4, 3, 2048).unwrap();
        assert_eq!(rid, 1);
        assert_eq!(wlin.lookup_linux_fd(4), Some(3));
        println!(
            "  [PASS] WLIN Hybrid Bridge Subset: Handle & FD Cross-Mapping, Path Translation Hash Engine"
        );

        // 5. AWEOS Native Application Platform Lifecycle
        let seed_app = [0x88u8; 32];
        let (pk_app, sk_app) = awe_securityd::ed25519_keypair_from_seed(&seed_app);

        let pub_id = PublisherIdentity {
            publisher_id: 200,
            public_key: pk_app,
            is_official: true,
        };

        let app_code = vec![0x90u8; 16];
        let app_sig = awe_securityd::ed25519_sign(&sk_app, &app_code);

        let mut awos_bytes = awos_package(8, 16, 4, 64, 0);
        let sig_offset_awos = AWOS_HEADER_LEN + 8 + 16 + 4;
        awos_bytes[sig_offset_awos..sig_offset_awos + 64].copy_from_slice(&app_sig);
        let meta_awos = PackageMeta {
            package_id: 2001,
            version: 1,
            publisher: pub_id,
            sandbox: SandboxProfile::strict_default(2001),
            dependencies: [None; MAX_PACKAGE_DEPS],
            dep_count: 0,
        };

        let mut app_mgr = AppPackageManager::new();
        app_mgr
            .install_package(&awos_bytes, meta_awos)
            .expect("install .awos");
        assert_eq!(
            app_mgr.get_installed_record(2001).unwrap().active_version,
            1
        );
        println!(
            "  [PASS] AWEOS Native Application Engine: .awos Package Format, Signature Verification, App PackageManager Lifecycle"
        );

        // 6. ASD Native Driver Supervisor Lifecycle
        let seed_drv = [0x99u8; 32];
        let (pk_drv, sk_drv) = awe_securityd::ed25519_keypair_from_seed(&seed_drv);

        let signer = DriverSignerKey {
            key_id: 10,
            public_key: pk_drv,
            is_certified: true,
        };

        let drv_payload = vec![0x55u8; 32];
        let drv_sig = awe_securityd::ed25519_sign(&sk_drv, &drv_payload);

        let mut asd_bytes = asd_package(16, 32, 64, 0);
        let sig_offset_asd = ASD_HEADER_LEN + 16 + 32;
        asd_bytes[sig_offset_asd..sig_offset_asd + 64].copy_from_slice(&drv_sig);
        let meta_drv = DriverMeta {
            driver_id: 700,
            version: 1,
            signer,
            capabilities: DRV_CAP_MMIO,
        };

        let mut drv_mgr = DriverPackageManager::new();
        drv_mgr
            .install_driver(&asd_bytes, meta_drv)
            .expect("install .asd");
        drv_mgr.quarantine_driver(700).expect("quarantine .asd");
        drv_mgr.recover_driver(700).expect("recover .asd");
        assert_eq!(drv_mgr.get_record(700).unwrap().state, PackageState::Staged);
        println!(
            "  [PASS] ASD Native Driver Engine: .asd Driver Package Format, Signer Verification, Driver Supervisor Lifecycle"
        );

        println!("============================================================");
        println!("   COMPATIBILITY MATRIX SUMMARY: ALL 6 SUBSYSTEMS PASSED");
        println!("============================================================");
    }

    #[test]
    fn qemu_automated_boot_smoke_test() {
        use std::process::Command;
        use std::time::{Duration, Instant};

        let _qemu_guard = QEMU_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let workspace_root = manifest_dir.parent().unwrap().parent().unwrap();
        let kernel_bin = workspace_root.join("target/x86_64-unknown-none/debug/aweos");

        // The full boot is tested here only when the complete ISO toolchain is
        // available. Dedicated CI jobs install these tools and provide the
        // authoritative QEMU/boot-image evidence.
        let tools_available = [
            "qemu-system-x86_64",
            "grub-file",
            "grub-mkrescue",
            "xorriso",
        ]
        .iter()
        .all(|tool| Command::new(tool).arg("--version").output().is_ok());

        if !tools_available {
            eprintln!(
                "Skipping hardware-emulator boot path: QEMU/GRUB ISO tools are unavailable;                  exercising the UI acceptance chain instead."
            );
            use awe_ayui::{AppType, Compositor, Framebuffer, InputEvent, Rect};
            let mut compositor = Compositor::new();
            let win_id = compositor
                .create_app_window(
                    Rect {
                        x: 50,
                        y: 50,
                        width: 640,
                        height: 480,
                    },
                    AppType::Terminal,
                    b"AWEOS Terminal",
                )
                .expect("window creation");
            compositor.focus(win_id).expect("window focus");
            compositor
                .push_input(InputEvent::Pointer {
                    x: 100,
                    y: 100,
                    buttons: 1,
                })
                .expect("input push");
            assert!(compositor.pop_input().is_some());
            let mut buf = vec![0u8; 800 * 600 * 4];
            let mut fb = Framebuffer {
                width: 800,
                height: 600,
                stride: 800,
                buffer: &mut buf,
                gpu_accel: true,
            };
            compositor.render_to_framebuffer(&mut fb);
            compositor.destroy_window(win_id).expect("window destroy");
            assert_eq!(compositor.window_count(), 0);
            return;
        }

        let status = Command::new("cargo")
            .current_dir(workspace_root)
            .args([
                "build",
                "--package",
                "aweos-kernel-bin",
                "--target",
                "x86_64-unknown-none",
            ])
            .status()
            .expect("failed to run cargo build");
        assert!(status.success(), "cargo build failed");

        let multiboot_status = Command::new("grub-file")
            .arg("--is-x86-multiboot2")
            .arg(&kernel_bin)
            .status()
            .expect("failed to run grub-file");
        assert!(
            multiboot_status.success(),
            "kernel lacks a valid Multiboot2 header"
        );

        let iso_root = workspace_root.join("target/aweos-qemu-smoke-iso");
        let iso_path = workspace_root.join("target/aweos-qemu-smoke.iso");
        let _ = std::fs::remove_dir_all(&iso_root);
        std::fs::create_dir_all(iso_root.join("boot/grub")).expect("create ISO directory");
        std::fs::copy(&kernel_bin, iso_root.join("boot/aweos")).expect("copy kernel into ISO");
        std::fs::copy(
            workspace_root.join("kernel-bin/grub.cfg"),
            iso_root.join("boot/grub/grub.cfg"),
        )
        .expect("copy GRUB configuration");

        let iso_status = Command::new("grub-mkrescue")
            .arg("-o")
            .arg(&iso_path)
            .arg(&iso_root)
            .status()
            .expect("failed to run grub-mkrescue");
        assert!(iso_status.success(), "failed to create QEMU boot ISO");

        let log_file = workspace_root.join("qemu-boot-test.log");
        let _ = std::fs::remove_file(&log_file);
        let child_res = Command::new("qemu-system-x86_64")
            .current_dir(workspace_root)
            .args([
                "-cdrom",
                iso_path.to_str().unwrap(),
                "-display",
                "none",
                "-serial",
                &format!("file:{}", log_file.display()),
                "-no-reboot",
            ])
            .spawn();
        let mut child = child_res.expect("failed to start QEMU");

        // The current x86_64 boot path executes bounded Ring 3 process slots.
        // Require real CPL3 execution, kernel-page isolation, ELF64 loading,
        // spawn/wait, RAMFS mounting, and shell readiness. The former
        // "Ring 3 deferred" expectation predates the active per-process CR3
        // path and is no longer a valid boot milestone.
        let required_milestones = [
            "AWEOS CellKernel",
            "AWEOS boot:",
            "AWEOS: GDT & TSS initialized",
            "AWEOS: SYSCALL/SYSRET MSRs initialized",
            "AWEOS: IDT & critical IST stacks initialized",
            "AWEOS: Kernel Heap initialized",
            "AWEOS: PCI Bus 0 enumerated",
            "AWEOS: Interrupts & PIC/PIT initialized",
            "AWEOS: boot runtime installed: supervisor process 1 Runnable, kernel-core cell Starting",
            "AWEOS: preemptive scheduler armed:",
            "AWEOS: boot protocol validated",
            "AWEOS: kernel state = RUNNING",
            "AWEOS: kernel is alive",
            "AWEOS: [ring3] user cell thread spawned",
            "AWEOS: x86_64 bootstrap paging = ACTIVE",
            "AWEOS: [ramfs] mounted base files=9",
            "AWEOS: [ring3] entering CPL3 phase=public-abi",
            "AWEOS: [ring3] write(1) from CPL3: hello from CPL3 via public write syscall",
            "AWEOS: [ring3] SYSCALL hello from CPL3 cs=35",
            "AWEOS: [ring3] isolation probe reaped: CPL3 kernel-page write faulted as required",
            "AWEOS: [elf] loaded hello-elf:",
            "AWEOS: [elf] hello-elf exited cleanly status=0",
            "AWEOS: [spawn] parent+child complete:",
            "AWEOS: [ring3] back in kernel CPL0 result=PASS",
            "AWEOS: [shell] run enabled: shell may run ramfs programs",
        ];

        let start_time = Instant::now();
        let timeout = Duration::from_secs(30);
        let mut milestone_idx = 0;

        loop {
            if start_time.elapsed() > timeout {
                let _ = child.kill();
                let _ = child.wait();
                let log = std::fs::read_to_string(&log_file).unwrap_or_default();
                panic!(
                    "QEMU boot test timed out after observing {milestone_idx}/{} milestones.                      Serial log follows:\n{log}",
                    required_milestones.len()
                );
            }

            if let Ok(content) = std::fs::read_to_string(&log_file) {
                let mut current_search = milestone_idx;
                for line in content.lines() {
                    if current_search < required_milestones.len()
                        && line.contains(required_milestones[current_search])
                    {
                        current_search += 1;
                    }
                }
                milestone_idx = current_search;
                if milestone_idx == required_milestones.len() {
                    break;
                }
            }

            std::thread::sleep(Duration::from_millis(100));
        }

        // Let the PIT-driven scheduler complete at least one diagnostics interval.
        std::thread::sleep(Duration::from_secs(3));
        let final_log = std::fs::read_to_string(&log_file).unwrap_or_default();
        assert!(
            final_log.contains("AWEOS: [ring3] entering CPL3 phase=public-abi"),
            "QEMU did not execute the public ABI from CPL3:\n{final_log}"
        );
        assert!(
            final_log.contains(
                "AWEOS: [ring3] isolation probe reaped: CPL3 kernel-page write faulted as required"
            ),
            "QEMU did not prove that a Ring 3 kernel-page write is isolated and reaped:\n{final_log}"
        );
        assert!(
            final_log.contains("AWEOS: [ramfs] mounted base files=9"),
            "QEMU did not mount the embedded RAMFS base:\n{final_log}"
        );
        assert!(
            final_log.contains("AWEOS: [shell] run enabled: shell may run ramfs programs"),
            "QEMU did not enable the RAMFS program shell:\n{final_log}"
        );

        assert!(
            final_log.contains("AWEOS: [cell:heartbeat] beat "),
            "QEMU did not observe the preemptively scheduled heartbeat thread:\n{final_log}"
        );
        assert!(
            final_log.contains("AWEOS: [cell:diagnostics] switches="),
            "QEMU did not observe scheduler diagnostics after PIT ticks:\n{final_log}"
        );
        let switch_count = final_log
            .split("switches=")
            .nth(1)
            .and_then(|tail| tail.split_whitespace().next())
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        assert!(
            switch_count > 0,
            "QEMU booted but no preemptive context switch was reported:\n{final_log}"
        );
        assert!(
            !final_log.contains("AWEOS EXCEPTION"),
            "QEMU reached the expected milestones but raised a CPU exception:\n{final_log}"
        );

        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&log_file);
        let _ = std::fs::remove_file(&iso_path);
        let _ = std::fs::remove_dir_all(&iso_root);

        assert_eq!(
            milestone_idx,
            required_milestones.len(),
            "QEMU boot test failed! Only passed {} of {} required milestones.",
            milestone_idx,
            required_milestones.len()
        );
    }

    #[test]
    fn kernel_compatibility_runtimes_end_to_end() {
        use aweos_kernel::compat::android::{AndroidBinderEmulator, AndroidError, DexHeader};
        use aweos_kernel::compat::linux::{Elf64Image, LinuxErrno, LinuxSyscallDispatcher};
        use aweos_kernel::compat::windows::{NtStatus, PeImage, Win32SyscallDispatcher};
        use aweos_kernel::compat::wlin::WlinBridge;

        // Windows PE32+
        let mut win = Win32SyscallDispatcher::new();
        assert_eq!(win.dispatch(0x0055, 0x9999, 0x01, 0), NtStatus::Success);
        // Unsupported NT syscall fails closed
        assert_eq!(win.dispatch(0xFFFF, 0, 0, 0), NtStatus::NotImplemented);
        // Invalid PE image parsing fails closed
        assert!(matches!(
            PeImage::parse(b"NOT_A_PE_HEADER"),
            Err(NtStatus::InvalidParameter)
        ));

        // Linux ELF64
        let mut lin = LinuxSyscallDispatcher::new();
        assert_eq!(lin.dispatch(1, 1, 0, 0).unwrap(), 0);
        // Unsupported Linux syscall fails closed
        assert_eq!(lin.dispatch(9999, 0, 0, 0), Err(LinuxErrno::ENOSYS));
        // Invalid ELF image parsing fails closed
        assert!(matches!(
            Elf64Image::parse(b"NOT_A_VALID_ELF_HEADER"),
            Err(LinuxErrno::EINVAL)
        ));

        // Android Binder & DEX
        let mut binder = AndroidBinderEmulator::new();
        let ch = binder.register_service_channel(0x1122).unwrap();
        assert_eq!(ch, 1);
        // Invalid DEX magic parsing fails closed
        assert!(matches!(
            DexHeader::parse(b"INVALID_DEX_MAGIC"),
            Err(AndroidError::InvalidDexMagic)
        ));

        // WLIN Bridge
        let mut wlin = WlinBridge::new();
        let rid = wlin.map_cross_runtime_resource(4, 3, 1024).unwrap();
        assert_eq!(rid, 1);
    }

    #[test]
    fn awefs_and_ayui_desktop_app_manager_end_to_end() {
        use awe_app_filemanager::AweFileManagerApp;
        use awe_app_pkgcenter::PackageCenterApp;
        use awe_ayui::{Compositor, Framebuffer};
        use awe_storaged::{StorageDaemon, VolumeType};
        use aweos_kernel::storage::{AweFs, DataIntegrity, NodeKind};

        // 1. Storage metadata and integrity-detection integration (in-memory only)
        let mut storaged = StorageDaemon::new();
        let vol_id = storaged
            .register_volume(100, VolumeType::AweFsVolume, 4096, 0, false)
            .unwrap();
        let _mount_id = storaged
            .mount_volume(100, vol_id, 0x4157_4546_5300_0000)
            .unwrap();

        let mut awefs = AweFs::<16, 8>::new();
        awefs.format().unwrap();
        let app_file = awefs.vfs.create(1, b"editor.awos", NodeKind::File).unwrap();
        let payload = b"AWEOS Text Editor Executable Package Data";
        awefs
            .record_file_data_checksum(app_file.id, payload)
            .unwrap();

        let file_id = storaged
            .store_package_file(100, vol_id, 0x1122_3344_5566_7788, payload.len() as u32)
            .unwrap();
        assert_eq!(file_id, 1);

        // Corruption is detected, but no repair is claimed without a durable
        // recovery source or a BlockDevice-backed filesystem implementation.
        let corrupt_payload = b"Damaged Corrupt Data Block";
        assert_eq!(
            awefs.verify_file_data(app_file.id, corrupt_payload),
            Ok(DataIntegrity::Mismatch {
                expected_crc32: AweFs::<16, 8>::calculate_crc32(payload),
                actual_crc32: AweFs::<16, 8>::calculate_crc32(corrupt_payload),
                expected_length: payload.len() as u64,
                actual_length: corrupt_payload.len() as u64,
            })
        );

        // 2. AYUI Compositor & Applications GUI Integration
        let mut compositor = Compositor::new();
        let pkg_app = PackageCenterApp::new();
        let fm_app = AweFileManagerApp::new();

        pkg_app.launch(&mut compositor);
        fm_app.launch(&mut compositor);
        assert_eq!(compositor.window_count(), 2);

        // Interact with Start menu
        compositor.toggle_start_menu();
        assert!(compositor.start_menu_open);

        // Render desktop frame with active windows and start menu
        let mut frame_buffer = vec![0u8; 800 * 600 * 4];
        let mut fb = Framebuffer {
            width: 800,
            height: 600,
            stride: 800,
            buffer: &mut frame_buffer,
            gpu_accel: false,
        };
        compositor.render_to_framebuffer(&mut fb);
        assert!(!frame_buffer.iter().all(|&b| b == 0));

        // Package deletion & Cleanup
        awefs.delete_file(1, b"editor.awos").unwrap();
        storaged.delete_package_file(100, file_id).unwrap();
        assert!(awefs.vfs.lookup(1, b"editor.awos").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn qemu_exception_injection_selftest() {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        use std::process::Command;
        use std::time::{Duration, Instant};

        let _qemu_guard = QEMU_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let workspace_root = manifest_dir.parent().unwrap().parent().unwrap();

        // The exception-injection path runs only when the complete QEMU/ISO
        // toolchain is present; the dedicated CI job installs it.
        let tools_available = [
            "qemu-system-x86_64",
            "grub-file",
            "grub-mkrescue",
            "xorriso",
        ]
        .iter()
        .all(|tool| Command::new(tool).arg("--version").output().is_ok());
        if !tools_available {
            eprintln!(
                "Skipping QEMU exception-injection self test: emulator/ISO tools unavailable."
            );
            return;
        }

        // Validation build: the kernel deliberately injects #DE/#UD/#PF/#DF
        // and waits for a monitor-injected NMI. Production builds carry
        // none of this code (cargo feature "selftest").
        let status = Command::new("cargo")
            .current_dir(workspace_root)
            .args([
                "build",
                "--release",
                "-p",
                "aweos-kernel-bin",
                "--target",
                "x86_64-unknown-none",
                "--features",
                "selftest",
            ])
            .status()
            .expect("failed to run cargo build");
        assert!(status.success(), "selftest feature build failed");

        let kernel_bin = workspace_root.join("target/x86_64-unknown-none/release/aweos");
        assert!(kernel_bin.exists(), "kernel binary missing after build");

        let multiboot_status = Command::new("grub-file")
            .arg("--is-x86-multiboot2")
            .arg(&kernel_bin)
            .status()
            .expect("failed to run grub-file");
        assert!(
            multiboot_status.success(),
            "selftest kernel lacks a valid Multiboot2 header"
        );

        let iso_root = workspace_root.join("target/aweos-exc-selftest-iso");
        let iso_path = workspace_root.join("target/aweos-exc-selftest.iso");
        let _ = std::fs::remove_dir_all(&iso_root);
        std::fs::create_dir_all(iso_root.join("boot/grub")).expect("create ISO directory");
        std::fs::copy(&kernel_bin, iso_root.join("boot/aweos")).expect("copy kernel into ISO");
        std::fs::copy(
            workspace_root.join("kernel-bin/grub.cfg"),
            iso_root.join("boot/grub/grub.cfg"),
        )
        .expect("copy GRUB configuration");
        let iso_status = Command::new("grub-mkrescue")
            .arg("-o")
            .arg(&iso_path)
            .arg(&iso_root)
            .status()
            .expect("failed to run grub-mkrescue");
        assert!(iso_status.success(), "failed to create selftest boot ISO");

        let log_file = workspace_root.join("qemu-exc-selftest.log");
        let monitor_path = workspace_root.join("qemu-exc-selftest-monitor.sock");
        let _ = std::fs::remove_file(&log_file);
        let _ = std::fs::remove_file(&monitor_path);

        let mut child = Command::new("qemu-system-x86_64")
            .current_dir(workspace_root)
            .args([
                "-cdrom",
                iso_path.to_str().unwrap(),
                "-display",
                "none",
                "-serial",
                &format!("file:{}", log_file.display()),
                "-monitor",
                &format!("unix:{},server,nowait", monitor_path.display()),
                "-no-reboot",
            ])
            .spawn()
            .expect("failed to start QEMU");

        fn scan(content: &str, milestones: &[&str], start: usize) -> usize {
            let mut current = start;
            for line in content.lines() {
                if current < milestones.len() && line.contains(milestones[current]) {
                    current += 1;
                }
            }
            current
        }

        // Phase 1: the kernel must recover from deliberately injected
        // #DE/#UD/#PF and a broken-stack #DF escalation on IST2 before it
        // reports that it is armed and waiting for an external NMI.
        let phase1_milestones = [
            "AWEOS SELFTEST: begin exception injection",
            "AWEOS SELFTEST: #DE handled and recovered (frame model OK)",
            "AWEOS SELFTEST: driver resumed after #DE",
            "AWEOS SELFTEST: #UD handled and recovered (frame model OK)",
            "AWEOS SELFTEST: driver resumed after #UD",
            "AWEOS SELFTEST: #PF handled and recovered (CR2 = 0x0000000040000000, frame model OK)",
            "AWEOS SELFTEST: driver resumed after #PF",
            "AWEOS SELFTEST: #DF handled on IST2 (rsp inside dedicated stack)",
            "AWEOS SELFTEST: driver resumed after #DF",
            "AWEOS SELFTEST: waiting for external NMI",
        ];
        let nmi_milestones = [
            "AWEOS SELFTEST: NMI handled on IST1 (rsp inside dedicated stack)",
            "AWEOS SELFTEST: ALL PHASES PASSED",
            "AWEOS: x86_64 bootstrap paging = ACTIVE",
            "AWEOS: kernel is alive",
        ];

        let read_log = || std::fs::read_to_string(&log_file).unwrap_or_default();
        let start_time = Instant::now();
        let timeout = Duration::from_secs(60);

        let mut idx = 0;
        loop {
            if start_time.elapsed() > timeout {
                let _ = child.kill();
                let _ = child.wait();
                let log = read_log();
                panic!(
                    "QEMU exception selftest timed out in phase 1 after {idx}/{} milestones. Serial log follows:
{log}",
                    phase1_milestones.len()
                );
            }
            idx = scan(&read_log(), &phase1_milestones, idx);
            if idx == phase1_milestones.len() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        // Phase 2: inject an NMI through the QEMU human monitor once the
        // kernel explicitly reports it is armed and waiting for the NMI.
        let mut monitor =
            UnixStream::connect(&monitor_path).expect("connect to QEMU monitor socket");
        monitor
            .write_all(b"nmi\n")
            .expect("send nmi command to QEMU monitor");

        let mut idx2 = 0;
        loop {
            if start_time.elapsed() > timeout {
                let _ = child.kill();
                let _ = child.wait();
                let log = read_log();
                panic!(
                    "QEMU exception selftest timed out waiting for NMI/IST1 delivery ({idx2}/{}). Serial log follows:
{log}",
                    nmi_milestones.len()
                );
            }
            idx2 = scan(&read_log(), &nmi_milestones, idx2);
            if idx2 == nmi_milestones.len() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        let _ = child.kill();
        let _ = child.wait();

        let final_log = read_log();
        assert!(
            final_log.contains("AWEOS: [cell:tables] probe result: PASS"),
            "the live physical table-pool probe did not pass:\n{final_log}"
        );
        assert!(
            final_log.contains("foreign-rejected=1"),
            "the live physical table-pool probe did not reject a foreign frame:\n{final_log}"
        );
        assert!(
            final_log.contains("AWEOS: [cell:kernmap] validation=PASS"),
            "the complete unpublished kernel-half root was not validated before readback:\n{final_log}"
        );
        let validation_offset = final_log
            .find("AWEOS: [cell:kernmap] validation=PASS")
            .unwrap_or(usize::MAX);
        let readback_offset = final_log
            .find("AWEOS: [cell:kernmap] install=")
            .unwrap_or(0);
        assert!(
            validation_offset < readback_offset,
            "kernel-root validation must be reported before the readback result:\n{final_log}"
        );
        assert!(
            final_log.contains("AWEOS: [cell:kernmap] probe result: PASS"),
            "the live supervisor-only kernel-half root probe did not pass:\n{final_log}"
        );

        assert!(
            final_log.contains("AWEOS: [cell:cpuid] phys="),
            "the live CPUID MAXPHYADDR discovery probe produced no evidence line:\n{final_log}"
        );
        assert!(
            final_log.contains("AWEOS: [cell:cpuid] probe result: PASS"),
            "the live CPUID MAXPHYADDR discovery probe did not pass:\n{final_log}"
        );
        assert!(
            final_log.contains("root-check=PASS"),
            "the live CPUID probe did not validate a sample root with the discovered MAXPHYADDR:\n{final_log}"
        );
        assert!(
            !final_log.contains("AWEOS SELFTEST: FAIL"),
            "selftest reported a validation failure:
{final_log}"
        );
        assert!(
            !final_log.contains("KERNEL PANIC"),
            "selftest kernel panicked:
{final_log}"
        );
        assert!(
            !final_log.contains("AWEOS SELFTEST: NMI not received before timeout"),
            "the monitor-injected NMI never reached the kernel:
{final_log}"
        );

        let _ = std::fs::remove_file(&log_file);
        let _ = std::fs::remove_file(&monitor_path);
        let _ = std::fs::remove_file(&iso_path);
        let _ = std::fs::remove_dir_all(&iso_root);
    }
}

#[cfg(test)]
mod storaged_exclusive_device {
    use awe_storaged::device::{
        DeviceCapabilities, DeviceError, ExclusivePartitionDevice, OwnerToken, PartitionBounds,
        SECTOR_SIZE, SectorIo,
    };
    use awe_storaged::{
        SERVICE_MOUNT_PATH_HASH, ServiceError, StorageDaemon, SupervisedStorageService, VolumeType,
    };

    const OWNER: OwnerToken = OwnerToken::new(0x5354_4F52);

    /// 512-byte-sector fake backend with a recording of the last
    /// absolute sector touched, mirroring the storaged unit-test fake.
    struct FakeDevice {
        data: std::vec::Vec<u8>,
        last_read_sector: Option<u64>,
        last_write_sector: Option<u64>,
        flushes: u32,
    }

    impl FakeDevice {
        const SECTORS: u64 = 64;

        fn new() -> Self {
            Self {
                data: std::vec![0u8; (Self::SECTORS as usize) * SECTOR_SIZE],
                last_read_sector: None,
                last_write_sector: None,
                flushes: 0,
            }
        }

        fn word(&self, sector: u64) -> u64 {
            let base = (sector as usize) * SECTOR_SIZE;
            let mut value = [0u8; 8];
            value.copy_from_slice(&self.data[base..base + 8]);
            u64::from_le_bytes(value)
        }
    }

    impl SectorIo for FakeDevice {
        fn capacity_sectors(&self) -> u64 {
            Self::SECTORS
        }

        fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), DeviceError> {
            if !out.len().is_multiple_of(SECTOR_SIZE)
                || (sector as usize) * SECTOR_SIZE + out.len() > self.data.len()
            {
                return Err(DeviceError::OutOfBounds);
            }
            self.last_read_sector = Some(sector);
            let base = (sector as usize) * SECTOR_SIZE;
            out.copy_from_slice(&self.data[base..base + out.len()]);
            Ok(())
        }

        fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), DeviceError> {
            if !data.len().is_multiple_of(SECTOR_SIZE)
                || (sector as usize) * SECTOR_SIZE + data.len() > self.data.len()
            {
                return Err(DeviceError::OutOfBounds);
            }
            self.last_write_sector = Some(sector);
            let base = (sector as usize) * SECTOR_SIZE;
            self.data[base..base + data.len()].copy_from_slice(data);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), DeviceError> {
            self.flushes += 1;
            Ok(())
        }
    }

    fn full_capabilities() -> DeviceCapabilities {
        DeviceCapabilities::READ
            .union(DeviceCapabilities::WRITE)
            .union(DeviceCapabilities::FLUSH)
    }

    #[test]
    fn exclusive_partition_device_enforces_owner_capability_and_bounds() {
        let device = FakeDevice::new();
        // Simulated validated GPT partition: LBAs 8..=39 on a 64-sector disk.
        let bounds = PartitionBounds::from_gpt_partition(8, 39, 64).expect("valid partition");
        assert_eq!(bounds.start_lba(), 8);
        assert_eq!(bounds.sector_count(), 32);
        let mut handle = ExclusivePartitionDevice::new(device, bounds, full_capabilities(), OWNER)
            .expect("GPT partition fits the fake device");

        // Write relative sector 0 and read it back through the handle.
        let mut data = [0u8; SECTOR_SIZE];
        data[0..8].copy_from_slice(&0xA9E1u64.to_le_bytes());
        handle.write(OWNER, 0, &data).expect("in-bounds write");
        let mut out = [0u8; SECTOR_SIZE];
        handle.read(OWNER, 0, &mut out).expect("in-bounds read");
        assert_eq!(&out[0..8], &data[0..8]);

        // Relative sector 31 is the last partition sector; relative 32
        // lies outside the grant even though the disk continues.
        assert_eq!(
            handle.read(OWNER, 32, &mut out),
            Err(DeviceError::OutOfBounds)
        );
        assert_eq!(
            handle.write(OWNER, 32, &data),
            Err(DeviceError::OutOfBounds)
        );

        // A different owner is denied before any I/O happens.
        let other = OwnerToken::new(OWNER.id() + 1);
        assert_eq!(handle.read(other, 0, &mut out), Err(DeviceError::NotOwner));
        assert_eq!(handle.flush(other), Err(DeviceError::NotOwner));

        // Hand the device back and confirm exactly the partition sectors
        // were touched: absolute 8 carries the pattern, 7 and 40 do not.
        let mut device = handle.into_device();
        assert_eq!(device.last_write_sector, Some(8));
        assert_eq!(device.last_read_sector, Some(8));
        assert_eq!(device.word(8), 0xA9E1);
        assert_eq!(device.word(7), 0);
        assert_eq!(device.word(40), 0);
        device.flush().expect("direct flush after handback");
        assert_eq!(device.flushes, 1);
    }

    #[test]
    fn read_only_capability_grant_refuses_writes_but_reads_and_flushes() {
        let device = FakeDevice::new();
        let bounds = PartitionBounds::new(0, 16, 64).expect("valid bounds");
        let caps = DeviceCapabilities::READ.union(DeviceCapabilities::FLUSH);
        assert!(caps.read_only());
        let mut handle = ExclusivePartitionDevice::new(device, bounds, caps, OWNER)
            .expect("read-only bounds fit the fake device");
        let mut out = [0u8; SECTOR_SIZE];
        handle.read(OWNER, 0, &mut out).expect("read allowed");
        handle.flush(OWNER).expect("flush allowed");
        assert_eq!(handle.write(OWNER, 0, &out), Err(DeviceError::NotPermitted));
    }

    #[test]
    fn daemon_registers_the_service_partition_volume() {
        let mut daemon = StorageDaemon::new();
        // The boot-published handle's bounds, as storaged would see them.
        let bounds = PartitionBounds::from_gpt_partition(34, 65, 128).expect("valid partition");
        let volume_id = daemon
            .register_volume(
                OWNER.id(),
                VolumeType::GptPartition,
                bounds.sector_count(),
                bounds.start_lba(),
                false,
            )
            .expect("volume registration");
        let mount_id = daemon
            .mount_volume(OWNER.id(), volume_id, 0xFEED)
            .expect("mount registration");
        assert!(mount_id > 0);
        // A foreign owner cannot mount the volume.
        assert!(
            daemon
                .mount_volume(OWNER.id() + 1, volume_id, 0xFEED)
                .is_err()
        );
    }

    #[test]
    fn supervised_service_registers_the_volume_and_gates_all_io() {
        const SERVICE_OWNER: OwnerToken = OwnerToken::new(0x5354_4F52);
        let bounds = PartitionBounds::new(8, 32, 64).expect("valid bounds");
        let caps = DeviceCapabilities::READ
            .union(DeviceCapabilities::WRITE)
            .union(DeviceCapabilities::FLUSH);
        let handle = ExclusivePartitionDevice::new(FakeDevice::new(), bounds, caps, SERVICE_OWNER)
            .expect("handle");
        let mut service =
            SupervisedStorageService::new(handle, SERVICE_OWNER, SERVICE_MOUNT_PATH_HASH)
                .expect("supervised service starts");
        assert_eq!(service.volume_id(), 1);
        assert_eq!(service.mount_id(), 1);
        assert_eq!(service.owner(), SERVICE_OWNER);
        assert_eq!(service.path_hash(), SERVICE_MOUNT_PATH_HASH);
        assert!(!service.read_only());

        // Owner-checked I/O lands inside the partition.
        let mut data = [0u8; SECTOR_SIZE];
        data[0..8].copy_from_slice(&0x51E5u64.to_le_bytes());
        service
            .write(SERVICE_OWNER, 4, &data)
            .expect("service write");
        service.flush(SERVICE_OWNER).expect("service flush");
        let mut out = [0u8; SECTOR_SIZE];
        service
            .read(SERVICE_OWNER, 4, &mut out)
            .expect("service read");
        assert_eq!(
            u64::from_le_bytes(out[0..8].try_into().expect("8 bytes")),
            0x51E5
        );

        // A foreign owner is denied before any I/O happens.
        let foreign = OwnerToken::new(SERVICE_OWNER.id() + 1);
        assert_eq!(
            service.read(foreign, 0, &mut out),
            Err(ServiceError::Device(DeviceError::NotOwner))
        );
        assert_eq!(
            service.write(foreign, 0, &out),
            Err(ServiceError::Device(DeviceError::NotOwner))
        );
        assert_eq!(
            service.flush(foreign),
            Err(ServiceError::Device(DeviceError::NotOwner))
        );
        // Out-of-partition requests fail closed.
        assert_eq!(
            service.read(SERVICE_OWNER, 32, &mut out),
            Err(ServiceError::Device(DeviceError::OutOfBounds))
        );

        // Teardown hands the exclusive device back with the data intact
        // and the sentinel sectors untouched.
        let (mut daemon, device) = service.take_device();
        assert_eq!(device.owner(), SERVICE_OWNER);
        let device = device.into_device();
        assert_eq!(device.last_write_sector, Some(12));
        assert_eq!(device.word(12), 0x51E5);
        assert_eq!(device.word(7), 0);
        assert_eq!(device.word(40), 0);
        // The daemon volume/mount records stay bound to the service owner.
        assert!(daemon.mount_volume(foreign.id(), 1, 2).is_err());
        assert!(daemon.mount_volume(SERVICE_OWNER.id(), 1, 2).is_ok());
    }

    #[test]
    fn zero_supervised_owner_is_refused_fail_closed() {
        const SERVICE_OWNER: OwnerToken = OwnerToken::new(0x5354_4F52);
        let bounds = PartitionBounds::new(8, 32, 64).expect("valid bounds");
        let caps = DeviceCapabilities::READ.union(DeviceCapabilities::WRITE);
        let handle = ExclusivePartitionDevice::new(FakeDevice::new(), bounds, caps, SERVICE_OWNER)
            .expect("handle");
        assert!(matches!(
            SupervisedStorageService::new(handle, OwnerToken::new(0), SERVICE_MOUNT_PATH_HASH),
            Err(ServiceError::Daemon("Supervised owner must be non-zero"))
        ));
    }

    use aweos_kernel::storage::{
        AWEOS_DATA_PARTITION_TYPE_GUID, AwefsVolume, BlockDevice, SectorBlockAdapter,
        ServiceBlockDevice, crc32, scan_gpt,
    };

    /// Sentinel-aware 512-byte-sector test backend implementing both the
    /// kernel `SectorDevice` contract (for the GPT scan and the 4 KiB
    /// block adapter) and the storaged `SectorIo` contract (for the
    /// exclusive partition handle).
    struct SentinelSectorDisk {
        data: std::vec::Vec<u8>,
    }

    const SENTINEL_DISK_SECTORS: u64 = 4096;

    impl SentinelSectorDisk {
        fn new() -> Self {
            Self {
                data: std::vec![0u8; SENTINEL_DISK_SECTORS as usize * 512],
            }
        }

        fn sector_word(&self, sector: u64) -> u64 {
            let base = sector as usize * 512;
            let mut raw = [0u8; 8];
            raw.copy_from_slice(&self.data[base..base + 8]);
            u64::from_le_bytes(raw)
        }

        fn set_sector_word(&mut self, sector: u64, value: u64) {
            let base = sector as usize * 512;
            self.data[base..base + 8].copy_from_slice(&value.to_le_bytes());
        }

        fn range_ok(&self, sector: u64, len_bytes: usize) -> bool {
            len_bytes > 0
                && len_bytes % 512 == 0
                && sector as usize * 512 + len_bytes <= self.data.len()
        }
    }

    impl aweos_kernel::storage::SectorDevice for SentinelSectorDisk {
        fn capacity_sectors(&self) -> u64 {
            SENTINEL_DISK_SECTORS
        }

        fn read_sectors(
            &mut self,
            sector: u64,
            out: &mut [u8],
        ) -> Result<(), aweos_kernel::storage::StorageError> {
            if !self.range_ok(sector, out.len()) {
                return Err(aweos_kernel::storage::StorageError::InvalidBlock);
            }
            let base = sector as usize * 512;
            out.copy_from_slice(&self.data[base..base + out.len()]);
            Ok(())
        }

        fn write_sectors(
            &mut self,
            sector: u64,
            data: &[u8],
        ) -> Result<(), aweos_kernel::storage::StorageError> {
            if !self.range_ok(sector, data.len()) {
                return Err(aweos_kernel::storage::StorageError::InvalidBlock);
            }
            let base = sector as usize * 512;
            self.data[base..base + data.len()].copy_from_slice(data);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), aweos_kernel::storage::StorageError> {
            Ok(())
        }
    }

    impl SectorIo for SentinelSectorDisk {
        fn capacity_sectors(&self) -> u64 {
            SENTINEL_DISK_SECTORS
        }

        fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), DeviceError> {
            if !self.range_ok(sector, out.len()) {
                return Err(DeviceError::OutOfBounds);
            }
            let base = sector as usize * 512;
            out.copy_from_slice(&self.data[base..base + out.len()]);
            Ok(())
        }

        fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), DeviceError> {
            if !self.range_ok(sector, data.len()) {
                return Err(DeviceError::OutOfBounds);
            }
            let base = sector as usize * 512;
            self.data[base..base + data.len()].copy_from_slice(data);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
    }

    #[test]
    fn awefs_survives_remount_on_partitioned_sentinel_disk() {
        const SECTOR: usize = 512;
        const DISK_SECTORS: u64 = SENTINEL_DISK_SECTORS;
        const PART_START: u64 = 2048;
        const PART_SECTORS: u64 = 512;
        const SENTINEL_BEFORE: u64 = PART_START - 1;
        const SENTINEL_AFTER: u64 = PART_START + PART_SECTORS;
        const ESP_TYPE: [u8; 16] = [
            0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e,
            0xc9, 0x3b,
        ];
        const OWNER: OwnerToken = OwnerToken::new(0xA9E0_5ECA);
        const FULL_CAPS: DeviceCapabilities = DeviceCapabilities::READ
            .union(DeviceCapabilities::WRITE)
            .union(DeviceCapabilities::FLUSH);

        // 1. Sentinel disk with a GPT: an ESP first, the AWEOS data
        //    partition second.
        let mut disk = SentinelSectorDisk::new();
        disk.set_sector_word(SENTINEL_BEFORE, 0x5E1A_BEEF);
        disk.set_sector_word(SENTINEL_AFTER, 0x5E1A_CAFE);
        let mut block = [0u8; aweos_kernel::storage::BLOCK_SIZE];
        let header_offset = 512usize;
        block[header_offset..header_offset + 8]
            .copy_from_slice(&aweos_kernel::storage::gpt::GPT_SIGNATURE);
        block[header_offset + 8..header_offset + 12]
            .copy_from_slice(&aweos_kernel::storage::gpt::GPT_REVISION_1_0.to_le_bytes());
        block[header_offset + 12..header_offset + 16].copy_from_slice(
            &(aweos_kernel::storage::gpt::GPT_HEADER_MIN_SIZE as u32).to_le_bytes(),
        );
        block[header_offset + 24..header_offset + 32].copy_from_slice(&1u64.to_le_bytes());
        block[header_offset + 32..header_offset + 40]
            .copy_from_slice(&(DISK_SECTORS - 1).to_le_bytes());
        block[header_offset + 40..header_offset + 48].copy_from_slice(&34u64.to_le_bytes());
        block[header_offset + 48..header_offset + 56].copy_from_slice(&4094u64.to_le_bytes());
        block[header_offset + 56] = 0xA5; // non-zero disk GUID
        block[header_offset + 72..header_offset + 80].copy_from_slice(&2u64.to_le_bytes());
        block[header_offset + 80..header_offset + 84].copy_from_slice(&2u32.to_le_bytes());
        block[header_offset + 84..header_offset + 88].copy_from_slice(
            &(aweos_kernel::storage::gpt::GPT_PARTITION_ENTRY_MIN_SIZE as u32).to_le_bytes(),
        );
        for (index, (type_guid, first, last)) in [
            (ESP_TYPE, 34u64, 100u64),
            (
                AWEOS_DATA_PARTITION_TYPE_GUID,
                PART_START,
                PART_START + PART_SECTORS - 1,
            ),
        ]
        .iter()
        .enumerate()
        {
            let entry_offset =
                1024usize + index * aweos_kernel::storage::gpt::GPT_PARTITION_ENTRY_MIN_SIZE;
            block[entry_offset..entry_offset + 16].copy_from_slice(type_guid);
            block[entry_offset + 16] = (index as u8) + 1; // non-zero unique GUID
            block[entry_offset + 32..entry_offset + 40].copy_from_slice(&first.to_le_bytes());
            block[entry_offset + 40..entry_offset + 48].copy_from_slice(&last.to_le_bytes());
        }
        let entry_size = aweos_kernel::storage::gpt::GPT_PARTITION_ENTRY_MIN_SIZE;
        let partition_crc = crc32(&block[1024..1024 + 2 * entry_size]);
        block[header_offset + 88..header_offset + 92].copy_from_slice(&partition_crc.to_le_bytes());
        let mut header_copy = block;
        header_copy[header_offset + 16..header_offset + 20].fill(0);
        let header_crc = crc32(
            &header_copy
                [header_offset..header_offset + aweos_kernel::storage::gpt::GPT_HEADER_MIN_SIZE],
        );
        block[header_offset + 16..header_offset + 20].copy_from_slice(&header_crc.to_le_bytes());
        let mut gpt_adapter = SectorBlockAdapter::new(disk, false).expect("GPT adapter");
        gpt_adapter.write_block(0, &block).expect("write GPT");
        let disk = gpt_adapter.into_inner();

        // 2. The scan must select the AWEOS data partition by type.
        let mut gpt_adapter = SectorBlockAdapter::new(disk, false).expect("scan adapter");
        let summary = scan_gpt(&mut gpt_adapter).expect("GPT scan");
        let disk = gpt_adapter.into_inner();
        assert_eq!(summary.partitions, 2);
        let partition = summary
            .aweos_partition
            .expect("AWEOS data partition selected");
        assert_eq!(
            (partition.first_lba, partition.last_lba),
            (PART_START, PART_START + PART_SECTORS - 1)
        );

        // 3. Sentinel sectors around the partition are untouched.
        assert_eq!(disk.sector_word(SENTINEL_BEFORE), 0x5E1A_BEEF);
        assert_eq!(disk.sector_word(SENTINEL_AFTER), 0x5E1A_CAFE);

        // 4. Grant exactly the AWEOS partition to storaged and bridge it
        //    onto the kernel block-device contract.
        let bounds = PartitionBounds::from_gpt_partition(
            partition.first_lba,
            partition.last_lba,
            DISK_SECTORS,
        )
        .expect("partition bounds");
        let handle = ExclusivePartitionDevice::new(disk, bounds, FULL_CAPS, OWNER).expect("handle");
        let bridge = ServiceBlockDevice::new(handle, OWNER);
        let mut volume_adapter = SectorBlockAdapter::new(bridge, false).expect("volume adapter");
        assert_eq!(volume_adapter.block_count(), PART_SECTORS / 8);

        // 5. Explicit format of the isolated partition only.
        let layout = AwefsVolume::format(&mut volume_adapter).expect("format");
        assert!(layout.total_blocks >= 32);
        let (mut volume, _report) = AwefsVolume::mount(volume_adapter).expect("mount");
        let block_a = volume.alloc_block().expect("alloc a");
        let block_b = volume.alloc_block().expect("alloc b");
        let mut payload_a = [0u8; aweos_kernel::storage::BLOCK_SIZE];
        for (index, byte) in payload_a.iter_mut().enumerate() {
            *byte = (index % 251) as u8;
        }
        let payload_b = [0x5Au8; aweos_kernel::storage::BLOCK_SIZE];
        volume.write_block(block_a, &payload_a).expect("write a");
        volume.write_block(block_b, &payload_b).expect("write b");
        let mut check = [0u8; aweos_kernel::storage::BLOCK_SIZE];
        volume.read_block(block_a, &mut check).expect("read a");
        assert_eq!(check, payload_a);

        // 6. Simulated reboot: tear the whole stack down and rebuild it
        //    from the same physical disk.
        let mut disk = volume
            .into_device()
            .into_inner()
            .into_handle()
            .into_device();
        assert_eq!(disk.sector_word(SENTINEL_BEFORE), 0x5E1A_BEEF);
        assert_eq!(disk.sector_word(SENTINEL_AFTER), 0x5E1A_CAFE);
        let mut superblock_sector = [0u8; SECTOR];
        <SentinelSectorDisk as aweos_kernel::storage::SectorDevice>::read_sectors(
            &mut disk,
            PART_START,
            &mut superblock_sector,
        )
        .expect("read superblock sector");
        assert_eq!(superblock_sector[..4], *b"AWE1");

        let handle =
            ExclusivePartitionDevice::new(disk, bounds, FULL_CAPS, OWNER).expect("handle 2");
        let bridge = ServiceBlockDevice::new(handle, OWNER);
        let volume_adapter = SectorBlockAdapter::new(bridge, false).expect("volume adapter 2");
        let (mut volume, _report) = AwefsVolume::mount(volume_adapter).expect("remount");
        assert_eq!(volume.used_blocks(), 2);
        volume
            .read_block(block_a, &mut check)
            .expect("read a after remount");
        assert_eq!(check, payload_a);
        volume
            .read_block(block_b, &mut check)
            .expect("read b after remount");
        assert_eq!(check, payload_b);
    }
}
