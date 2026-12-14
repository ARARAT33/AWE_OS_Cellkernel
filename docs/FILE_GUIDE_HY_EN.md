# AWE_OS_Cellkernel — Bilingual File Guide / Երկլեզու ֆայլային ուղեցույց

**Branch:** `main` · **Tracked files:** 380 · **Prepared from tree:** `d1cc444ee3532c88156f8cafba8ffdf42538d9e0`

This inventory describes every file path visible in the repository tree. The role of individual modules is a file-level orientation, not a claim that every line has been audited or that the feature is production-ready.

Այս ցանկը նկարագրում է ռեպոյի ծառում տեսանելի բոլոր ֆայլերը։ Մոդուլների նկարագրությունները ֆայլի մակարդակի կողմնորոշում են, ոչ թե պնդում, որ յուրաքանչյուր տող արդեն աուդիտ է անցել կամ հնարավորությունը պատրաստ է արտադրական օգտագործման։

## File inventory / Ֆայլերի ցանկ

### `.cargo/config.toml`
- **HY:** Կարգավորման ֆայլ՝ build/runtime/tooling վարքը սահմանելու համար։
- **EN:** Configuration file defining build, runtime, or tooling behavior.
- **Blob:** `4df2be2ddd9f3bf4eeafc38effd96bc7cd4ee786` · **Bytes:** 127

### `.github/workflows/aosin-installers.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `f41e2d6bc82c33e63549671ffd00d9ff19acf9c2` · **Bytes:** 1937

### `.github/workflows/boot-image.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `9c403c67b068b6ab7eab6fff4fd3a2012afb9e26` · **Bytes:** 3459

### `.github/workflows/branch-integration.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `2cfba0f46be689bc9b3711d272cf0147e4d8bbc2` · **Bytes:** 1475

### `.github/workflows/ci-diagnostics.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `b39038187d2cea51887af9109b097ddf887e8559` · **Bytes:** 3774

### `.github/workflows/ci.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `4d37d43d6bebe267ee1afc494b6d22efe4016304` · **Bytes:** 1162

### `.github/workflows/clippy-report.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `093546dc4471361b333aa115cb4b2629d574a0ea` · **Bytes:** 1514

### `.github/workflows/cloud-security.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `e7f1f13ea0a00fd07cdb40d53e334b14d74d52d3` · **Bytes:** 3450

### `.github/workflows/multi-arch-images.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `a836df4114e10597d57a14094570bf7f6c2159f4` · **Bytes:** 1735

### `.github/workflows/quality.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `5fb8c13a8093d1505e5a5f6bf79941b4de8f4108` · **Bytes:** 2221

### `.github/workflows/rustfmt-fix.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `93dd7ea871c22b3a372f1ee62284318924bbf27d` · **Bytes:** 1198

### `.github/workflows/virtio-runtime.yml`
- **HY:** GitHub Actions ավտոմատացման workflow՝ CI/validation/deployment քայլերով․ իրական trigger-ները և jobs-ը պետք է կարդալ ֆայլում։
- **EN:** GitHub Actions automation workflow for CI, validation, or deployment; triggers and jobs are defined in the file.
- **Blob:** `3627e73e3afd94f030f53ccadbad2dffdb6821ef` · **Bytes:** 7974

### `.gitignore`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `5bd98b88c5105129fa5ec46d07d1a0739c8b1422` · **Bytes:** 81

### `apps/calculator/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `16e05e97676f40d71291ace3abfd2cc7eed69eff` · **Bytes:** 133

### `apps/calculator/src/lib.rs`
- **HY:** Օգտատիրոջ տարածքի հավելվածի Rust մոդուլ կամ հավելվածի մուտքային շերտ։
- **EN:** Rust module or entry layer for a userspace application.
- **Blob:** `e36c18ffe41db311ddefd13197b9778583c80741` · **Bytes:** 3592

### `apps/filemanager/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `fd2896a4179cb4f1dd282c1a191bff26f67885ce` · **Bytes:** 186

### `apps/filemanager/src/lib.rs`
- **HY:** Օգտատիրոջ տարածքի հավելվածի Rust մոդուլ կամ հավելվածի մուտքային շերտ։
- **EN:** Rust module or entry layer for a userspace application.
- **Blob:** `209db1637bfe9a3710ed1c2a6f6a2f388dba4ab8` · **Bytes:** 3906

### `apps/pkgcenter/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `8583421e8b30fb1af2e998f12924cf25139f59c2` · **Bytes:** 178

### `apps/pkgcenter/src/lib.rs`
- **HY:** Օգտատիրոջ տարածքի հավելվածի Rust մոդուլ կամ հավելվածի մուտքային շերտ։
- **EN:** Rust module or entry layer for a userspace application.
- **Blob:** `21f601ad29c1f518d0d64e06b12d6e3afe32d47f` · **Bytes:** 4084

### `apps/recovery/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `d9a23da4d6735691a58a87b56655d9974605f646` · **Bytes:** 177

### `apps/recovery/src/lib.rs`
- **HY:** Օգտատիրոջ տարածքի հավելվածի Rust մոդուլ կամ հավելվածի մուտքային շերտ։
- **EN:** Rust module or entry layer for a userspace application.
- **Blob:** `d6e945826dc1601175ef75cc3701e3b40f8dbf5e` · **Bytes:** 2908

### `apps/settings/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `a19e042a3cb76362301ebee912048e2005748f22` · **Bytes:** 175

### `apps/settings/src/lib.rs`
- **HY:** Օգտատիրոջ տարածքի հավելվածի Rust մոդուլ կամ հավելվածի մուտքային շերտ։
- **EN:** Rust module or entry layer for a userspace application.
- **Blob:** `f1edebd8163d2e9d2489f406970b5fec92efd77d` · **Bytes:** 3660

### `apps/sysmon/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `bdba87666d2aa1dbdcec12b8034064f4e90207bd` · **Bytes:** 175

### `apps/sysmon/src/lib.rs`
- **HY:** Օգտատիրոջ տարածքի հավելվածի Rust մոդուլ կամ հավելվածի մուտքային շերտ։
- **EN:** Rust module or entry layer for a userspace application.
- **Blob:** `59c84c8b9625dafcf293dcb9978418bbe24ef28a` · **Bytes:** 3740

### `apps/terminal/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `8cbcb18728107fd524abb468af9686ab86b936d7` · **Bytes:** 177

### `apps/terminal/src/lib.rs`
- **HY:** Օգտատիրոջ տարածքի հավելվածի Rust մոդուլ կամ հավելվածի մուտքային շերտ։
- **EN:** Rust module or entry layer for a userspace application.
- **Blob:** `45549146e65589304a36fe258158c9831794e67f` · **Bytes:** 9726

### `apps/texteditor/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `678bb2fa8a70e161b09ab2963ee1661f82ebc723` · **Bytes:** 179

### `apps/texteditor/src/lib.rs`
- **HY:** Օգտատիրոջ տարածքի հավելվածի Rust մոդուլ կամ հավելվածի մուտքային շերտ։
- **EN:** Rust module or entry layer for a userspace application.
- **Blob:** `1e4234d83c17c37bf715c24a89c1bdc1f1c90577` · **Bytes:** 3311

### `ARCHITECTURE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `3d339c46b873051eda18ae3ed0b8f00c4b768fee` · **Bytes:** 3632

### `boot/arm/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `b2aa73545ba19af96be15b4f426dbc826e14209c` · **Bytes:** 128

### `boot/arm/src/lib.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `a2358642a1aace5e14cd9e4a7407af7a450e52e3` · **Bytes:** 2658

### `boot/aweloader/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `f7c7b8019b4b6c92d1026d5cab2399b905d9fc32` · **Bytes:** 141

### `boot/aweloader/src/anti_rollback.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `fa2afc9a367a97d87202e582dbc50e7fd00af310` · **Bytes:** 737

### `boot/aweloader/src/arch.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `ca20a643d06bbaaffc4c5ec4d927878382c3e92f` · **Bytes:** 1295

### `boot/aweloader/src/boot_result.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `f2ed36b37cc92c63408d632699e38ccfa87bcd6e` · **Bytes:** 604

### `boot/aweloader/src/checks.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `2a4d9f48d5c8963db2a2fef468abb63f8057ce38` · **Bytes:** 387

### `boot/aweloader/src/elf.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `81917dc34e04d133601dc5b02923c65a24e7a6f0` · **Bytes:** 1921

### `boot/aweloader/src/elf64.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `82dcce39d906752b99685a92001abe4c8913c327` · **Bytes:** 1823

### `boot/aweloader/src/fail.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `179787d12403fb0c8354710ebf5f62a235d1cbcc` · **Bytes:** 605

### `boot/aweloader/src/foreign_os.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `3c9c011ab84634f1222eeffe9ca90bceafd05372` · **Bytes:** 868

### `boot/aweloader/src/identity.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `b2014f03df3f1f91fa32b767fbc26285b8b61c6b` · **Bytes:** 835

### `boot/aweloader/src/lib.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `4f3aa69acabd84a220336760d0d94e1e475e9b3a` · **Bytes:** 2608

### `boot/aweloader/src/measure.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `0ea9930b70b82ada06d6c6224e202df3ca2d1cc9` · **Bytes:** 700

### `boot/aweloader/src/memory_map.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `fa7b9e4241fbe77f3ffe8212d3a5f55d4815dc6f` · **Bytes:** 1858

### `boot/aweloader/src/policy.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `6fb8ae99332e9b9bd2bd70bb73c4dad6872accb4` · **Bytes:** 1095

### `boot/aweloader/src/rollback.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `a67a98664f05ebe2b6421dcae02bb46b29061d11` · **Bytes:** 343

### `boot/aweloader/src/security.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `c9eb171012119ae60513c90de352eb565ed40ab8` · **Bytes:** 4262

### `boot/aweloader/src/uefi.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `2dbdc511bdc2a5b4a24ad8ccaff09b26e27caea3` · **Bytes:** 3847

### `boot/aweloader/src/validate.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `4783636bef9a8cf7817bd4ed86478317a0a9da73` · **Bytes:** 2086

### `boot/aweloader/src/verify.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `4f066ff94fefed5df93c0537490d3e9130332633` · **Bytes:** 1531

### `boot/protocol/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `9e8d6a6af8583c32cd103804b7cd7d8bfcb9927d` · **Bytes:** 131

### `boot/protocol/src/lib.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `b5cb6ddd471de14819bc09262a8fceb6ea0dab23` · **Bytes:** 3570

### `boot/README.md`
- **HY:** Այս ենթաբաժնի տեղային ուղեցույցը և դրա օգտագործման պայմանները։
- **EN:** Local guide and usage notes for this subcomponent.
- **Blob:** `b2b33d2a3531967f9eea75abdf5653b560a014b6` · **Bytes:** 1118

### `boot/riscv/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `a399792bb705ec3a594636af1763be22996bc5f1` · **Bytes:** 130

### `boot/riscv/src/lib.rs`
- **HY:** Բեռնման շղթայի կամ boot protocol-ի Rust բաղադրիչ։
- **EN:** Rust component of the boot chain or boot protocol.
- **Blob:** `3e0c58ab4abd116e96f7f6667a7534c7bcaf688d` · **Bytes:** 2187

### `boot/x86/bios/stage1.asm`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `a1c742505b090a0a6e8a484f5e62e553d3ff2510` · **Bytes:** 601

### `boot/x86/bios/stage1.s`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `10bbb5690e0ab7276c6ec9d9472cc61929fc0b00` · **Bytes:** 2474

### `boot/x86/README.md`
- **HY:** Այս ենթաբաժնի տեղային ուղեցույցը և դրա օգտագործման պայմանները։
- **EN:** Local guide and usage notes for this subcomponent.
- **Blob:** `662646b56194f3819144775a1bb3020706e8429f` · **Bytes:** 417

### `bootloader/README.md`
- **HY:** Այս ենթաբաժնի տեղային ուղեցույցը և դրա օգտագործման պայմանները։
- **EN:** Local guide and usage notes for this subcomponent.
- **Blob:** `831353e13d5736b0945157ff82d901ff61e7556b` · **Bytes:** 1229

### `build/implementation_queue.json`
- **HY:** Կարգավորման ֆայլ՝ build/runtime/tooling վարքը սահմանելու համար։
- **EN:** Configuration file defining build, runtime, or tooling behavior.
- **Blob:** `98339d6313c675dd8bc2821604ce0f0e5eb535eb` · **Bytes:** 5184

### `Cargo.lock`
- **HY:** Կախվածությունների ճշգրիտ լուծված տարբերակների lock ֆայլ․ ավտոմատ գեներացվող է։
- **EN:** Lockfile pinning resolved dependency versions; generated and not manually annotated.
- **Blob:** `6d7feec38a43b818a5fa370f432b679860e8460b` · **Bytes:** 13060

### `Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `d41ec8a6fad3fbf354b53edfb91346b639a81fa0` · **Bytes:** 1304

### `CHANGES_2026-11-02.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `f4a41605685771071cb5448a71e9cf3e490f1be9` · **Bytes:** 7998

### `docs/65_STABILITY_REMEDIATION.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `87df5b31394f5fe025b595de9d89f45a89e2d99a` · **Bytes:** 2465

### `docs/A_J_IMPLEMENTATION_STATUS.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `f459c92dd7825ce5578f94c9c4bd0e51c1e12064` · **Bytes:** 2050

### `docs/A_J_PCI_VIRTIO_BRIDGE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `f4c66e1c92df618791818cb8eb58c5bfae8121c5` · **Bytes:** 1576

### `docs/A_J_VIRTIO_BLOCK_STATUS_EVIDENCE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `9686e1534be59a2ad0d4da767f2c0dda3fe806a7` · **Bytes:** 1370

### `docs/A_J_VIRTIO_HARDENING_2026-08-18.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `85f7ffa38bce0254cd7cd207937941f90a354ef7` · **Bytes:** 1929

### `docs/A_J_VIRTIO_PCI_PROGRESS.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `63529c89b43bfda88bff1457ea520ae610968f7b` · **Bytes:** 1648

### `docs/A_J_VIRTIO_QEMU_EVIDENCE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `afa67acfa95a5a3c4d38b01e93171e26e6abcac7` · **Bytes:** 1695

### `docs/ABI.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `a8f8590821b6096a7e97cbd29fafa53e9e09f100` · **Bytes:** 1294

### `docs/ADVANCED-CELL-RUNTIME-ARCHITECTURE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `62e96fccb341055c62c63b0efdc0abf8827ada8e` · **Bytes:** 22154

### `docs/AI-DEVELOPMENT-LOG-2026-11-25-run19.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `2042e1d825921f1def1d41ab14ca2eba67ef906d` · **Bytes:** 10760

### `docs/AI-DEVELOPMENT-LOG-2026-11-27-run20.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `d25623f4a1dcd78faf0b583d8dbef9a40ed37aa3` · **Bytes:** 2687

### `docs/AI-DEVELOPMENT-LOG-2026-11-28-run21.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `85395b7cedc99c032865529fe9c9c95eae87a38f` · **Bytes:** 5915

### `docs/AI-DEVELOPMENT-LOG-2026-11-28-run22.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `bede50cb8700ae989de6533cac6ca3f4bb46d650` · **Bytes:** 2480

### `docs/AI-DEVELOPMENT-LOG-2026-11-29-run23.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `831ffc2fea365316829af90bab0f7d5f722e2c49` · **Bytes:** 4972

### `docs/AI-DEVELOPMENT-LOG.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `28eeb9a7c1415df1e7715f082b8fadf2155283f3` · **Bytes:** 207935

### `docs/AI-DEVELOPMENT-PLAN-2026-11-05.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `25972bb9c7c7966e0d90e2951c04bfde210e7ca5` · **Bytes:** 7129

### `docs/AI-DEVELOPMENT-PLAN-2026-11-07.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `91e9213dcf74c93c634e54ac267ace476609dbf7` · **Bytes:** 5832

### `docs/AI-DEVELOPMENT-PLAN-2026-11-09.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `3e7e025381bc0130e2082945089983df245f546e` · **Bytes:** 8973

### `docs/ARCHITECTURE_AUDIT_2026-11-12.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `ee90311e5c7fcaf26336438e4c63cc40880e511b` · **Bytes:** 5244

### `docs/ARCHITECTURE_AUDIT_2026-11-15.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `fb654b4af1cede1c3b80e07ccceb2de280894ecc` · **Bytes:** 10657

### `docs/AWE_CAPSULE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `144aa6e7af0f5e4bc607d6f3148621203f384b27` · **Bytes:** 1066

### `docs/AWE_OS_100_PERCENT_MASTER_PLAN.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `9b1a42accec2a5df6dceb32eb6848fbd8683a563` · **Bytes:** 11870

### `docs/AWE_OS_PROGRESS_2026-08-18.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `1ef767698d253850d5e5ada20fac75281eaa78c0` · **Bytes:** 1974

### `docs/AWE_XENOSENSE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `028767c830d6e556098775a1149b796c5c369f94` · **Bytes:** 4330

### `docs/BOOT_ARCHITECTURE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `e8ad4130584c58a15ba867345d7f16b099f0d732` · **Bytes:** 1541

### `docs/CELL_RUNTIME_IMPLEMENTATION_PLAN_2026-11-06.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `c520c66c2af51beb55aaca08cd7a29f3a445ef50` · **Bytes:** 12444

### `docs/CELL_RUNTIME.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `f8656654dfc6981c2be20241c117d0694dcbbc43` · **Bytes:** 18365

### `docs/CELLKERNEL_ARCHITECTURE_AUDIT_2026-11-05.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `4f2be0eed14a428d5c8f41d0c1e9a7db6e470c9f` · **Bytes:** 11679

### `docs/CELLKERNEL_HARDENING_2026-10-24.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `3247a3b89250bab448dcbfc107fc595edee72584` · **Bytes:** 1797

### `docs/CELLNET_ARCHITECTURE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `8a9c206650aab01b9853c14cfd573997399928b1` · **Bytes:** 10939

### `docs/CI_VERIFICATION_2026-11-08.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `eb0d7c4d2424a9d3657dc4c39a2d2d71f2ed85b9` · **Bytes:** 684

### `docs/CONFLICT_RESOLUTION_NOTE_2026-11-08.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `f2b225282b7cd53c6faac06e6ad769315632bddb` · **Bytes:** 493

### `docs/DRIVER_DATABASE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `42fe9f0013fbc7dd44b28cf1895c0e8e5c5805eb` · **Bytes:** 2542

### `docs/DRIVER_STRATEGY.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `ba764dfab3a6262856dcb8b8fecb36f467bafcb6` · **Bytes:** 3238

### `docs/DRIVER_SYSTEM.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `e669c1087eff79cd607b1d6d15c22b6a8c323308` · **Bytes:** 2273

### `docs/ECOSYSTEM.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `3e605dd3c0b7ca8634428b85c4e842a37389a6f3` · **Bytes:** 2482

### `docs/ENGINEERING_GUIDE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `3d50289247fbd7da076a7f1c5ef3d72db1dc182f` · **Bytes:** 4477

### `docs/engineering/2026-10-23-cellkernel-hardening.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `f2099e1922cc797a3479a2408ef274317768693f` · **Bytes:** 1194

### `docs/EXECUTION_LOG_2026-10-23.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `1ab386d3a36f6f902ba38b7cd6ca09c89289adab` · **Bytes:** 1504

### `docs/EXECUTION_PLAN_2026-10-22.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `03fed7528581913b63ac658f56e4c6a1b66352ef` · **Bytes:** 2470

### `docs/HARDWARE_SUPPORT.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `aed67f9d3122f8c8f8757cee3f3580acf75d88fd` · **Bytes:** 2802

### `docs/IMPLEMENTATION_MATRIX.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `352ef9367136d90c383d3193a81f91b69b6041b2` · **Bytes:** 6230

### `docs/IMPLEMENTATION_STATUS.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `749dd4b71fff75398c3e919905358d138b83527b` · **Bytes:** 1359

### `docs/INDEX.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `db0e0ccd2909148665ac11db0db9d78b02030576` · **Bytes:** 2456

### `docs/INTERRUPT_ENTRY_HARDENING_2026-11-02.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `94e54f67807c1c3228b4111de47dfe0ff4fe9e88` · **Bytes:** 6162

### `docs/IST_STACK_HARDENING_2026-11-03.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `e224e0ca5f8fe93b148dc767a73566a1ac134739` · **Bytes:** 3306

### `docs/LINUX_DRIVER_COVERAGE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `694c5af8b997394395410306d1bbbee3ce95581d` · **Bytes:** 3362

### `docs/MILESTONE_60_2.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `0b48a7537ef1a8652be34b0cf2c387002e74a5f9` · **Bytes:** 2148

### `docs/MILESTONE_60_5.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `9188b539cae69ee82e71a2c5f259fcbb5eb42b59` · **Bytes:** 3097

### `docs/MILESTONE_61_0.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `2b907b98bd21b9b910754dd0411fbb6e17923907` · **Bytes:** 1242

### `docs/MILESTONE_61_5.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `b6d31840680737b46981064aa2768342a1fb3ff0` · **Bytes:** 2089

### `docs/MILESTONE_62_0.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `9769aef48ebb20a4dd52892c236064fe8c796848` · **Bytes:** 2365

### `docs/MILESTONE_62_5.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `80451872ad60eb51c8853295d57bf6a3992a6b16` · **Bytes:** 2204

### `docs/MILESTONE_63_0.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `6455268082f1381d568116ea2a1ac23f386830c0` · **Bytes:** 1572

### `docs/MILESTONE_64_0.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `5853ace2068f8a0aa20f0e17582023c1081d7bbc` · **Bytes:** 2674

### `docs/MILESTONE_65_0.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `986e34cb81712e9ec661845b917ee50c2c686f34` · **Bytes:** 3076

### `docs/MILESTONE_A_TO_J_2026_08_18.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `63b07d19b27e97234d8486682e8742c9a2ecdd81` · **Bytes:** 2256

### `docs/MODULAR_SYSTEM_CONTRACT.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `571c6e491bb1afe38f2837d98f42c29b35bf8490` · **Bytes:** 2529

### `docs/NATIVE_FORMATS.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `df8fd9a14845f67cb37be5ff1746be05d67d4310` · **Bytes:** 1250

### `docs/PROCESS_DISPATCH_SESSION_2026-11-08.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `c7c968912fc30fec0d1996e535b9c34e87ed98f0` · **Bytes:** 8088

### `docs/PRODUCT_GAP_MATRIX.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `ffe7f8c7c89fed50c6ddfa18fed87f55f3bbd611` · **Bytes:** 9114

### `docs/RELEASE_EVIDENCE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `30c79db9afff28860a27923270237af1313cb7d2` · **Bytes:** 7032

### `docs/ROADMAP.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `7a339317938863b3514ac9c587da886ae4b8b80f` · **Bytes:** 1842

### `docs/SECURITY_MODEL.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `32742c10b975f82dce102d670fe3c782c655c3e2` · **Bytes:** 1051

### `docs/STORAGED_OWNERSHIP_HARDENING_2026-11-08.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `cee5423a33bbea52dab6d6d421225dff98f5c9dd` · **Bytes:** 2368

### `docs/UNIVERSAL_PLATFORM.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `52ff296e1b921c69a2425ca88ec88ecfc8beb4c2` · **Bytes:** 2724

### `docs/UNIVERSAL-PLATFORM.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `b64b06530f0ca3cb1dba209cc65a698c528654c8` · **Bytes:** 1881

### `DRIVER_APP_ARCHITECTURE.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `60af8645c879af0c5708e14cb2e58b709ab590ca` · **Bytes:** 3203

### `IMPLEMENTATION_ROADMAP.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `1eecd1a2a800cd3f8b9cfe9ca7b835f086ccd5b0` · **Bytes:** 17897

### `kernel-bin/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `c259e6e16772e086313f543b7c5c6deec50258fd` · **Bytes:** 355

### `kernel-bin/grub.cfg`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `3ca27f2a2c2c1440ae8569029c8005660c5baebf` · **Bytes:** 87

### `kernel-bin/linker.ld`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `4be631eb801554e937e4281ec25bf0d9fa031bf5` · **Bytes:** 713

### `kernel-bin/src/main.rs`
- **HY:** Rust source մոդուլ՝ main անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named main; exact APIs and side effects must be covered by the line guide.
- **Blob:** `2088f131acc28c846efd800a9d2c83f679235958` · **Bytes:** 24811

### `kernel/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `9308990c5875d9b76f889cfc23694de45b2cd386` · **Bytes:** 348

### `kernel/src/ac_boot_gate.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ ac_boot_gate ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the ac_boot_gate subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `908ab9cb33b5625495a1952138311408226c0a30` · **Bytes:** 3153

### `kernel/src/ac_completion.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ ac_completion ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the ac_completion subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `a02f865ddc4cb540d46a585aecda9284b3b85221` · **Bytes:** 9924

### `kernel/src/ac_runtime.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ ac_runtime ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the ac_runtime subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `b19c7336a5cea3ff7fc3aa819df5765d3db04b16` · **Bytes:** 12620

### `kernel/src/ai/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `12e2e46ca609507acc3ec41b3b282794b6027dc1` · **Bytes:** 5070

### `kernel/src/aosin/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `cec335de768a3bbdf57420572f87c15d0edaefd3` · **Bytes:** 5418

### `kernel/src/arch/aarch64/boot.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ boot ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the boot subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `3ca1d7bc702e30757b25af899c03728e5bc49525` · **Bytes:** 481

### `kernel/src/arch/aarch64/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `06eae7bece3546768df8abb9be383e45f11ad0fc` · **Bytes:** 407

### `kernel/src/arch/arm.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ arm ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the arm subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `75b12bf79652e93a0be227360646d90d92ab0b61` · **Bytes:** 122

### `kernel/src/arch/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `1abf05eaa2d1cd0618a3af1b2b402349a89f1cc4` · **Bytes:** 3120

### `kernel/src/arch/riscv/boot.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ boot ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the boot subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `f2ad2a5e9de6b814f066da25063d585be1588bb9` · **Bytes:** 335

### `kernel/src/arch/riscv/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `72ba1825ff6e7950ccf4c1562d491bad9b557a86` · **Bytes:** 408

### `kernel/src/arch/x86_64/boot.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ boot ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the boot subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `e4f57f3bfcd3a1a49a3daf9eb2c4bd1bfdfb774b` · **Bytes:** 771

### `kernel/src/arch/x86_64/cpuid_discovery.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ cpuid_discovery ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the cpuid_discovery subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `5e6ef7c33772caea05fe5a728d0b842207be2d00` · **Bytes:** 13814

### `kernel/src/arch/x86_64/cr3_contract.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ cr3_contract ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the cr3_contract subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `193e745934d0bf90564fbe47cd10bb4023e7c120` · **Bytes:** 14278

### `kernel/src/arch/x86_64/entry.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ entry ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the entry subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `296eb85b919e1bca912656d63126debe3fbe4399` · **Bytes:** 1589

### `kernel/src/arch/x86_64/gdt.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ gdt ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the gdt subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `4332e7d5ef4f7c2689e5001c215c11883bc32e81` · **Bytes:** 8492

### `kernel/src/arch/x86_64/idt.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ idt ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the idt subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `d178f5ef2b65ed7d6488d00960a1f42941c17616` · **Bytes:** 6673

### `kernel/src/arch/x86_64/interrupts.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ interrupts ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the interrupts subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `59302a285720fa88feee14eb53f7077ce49156d8` · **Bytes:** 2091

### `kernel/src/arch/x86_64/isr_stubs.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ isr_stubs ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the isr_stubs subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `085e8c4c6216970483b5e8ef9b38b9382cb227a4` · **Bytes:** 36986

### `kernel/src/arch/x86_64/isr.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ isr ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the isr subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `a932a7b62aa32459f0174d9a479158fb6552d11f` · **Bytes:** 6663

### `kernel/src/arch/x86_64/ist.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ ist ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the ist subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `42551c5cbdb88649e1da4450af5f0e4fbad2ebc7` · **Bytes:** 9166

### `kernel/src/arch/x86_64/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `898f9d512d7dfdfc41da6bdfc157ab663b925163` · **Bytes:** 3033

### `kernel/src/arch/x86_64/selftest.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ selftest ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the selftest subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `4cd921fbf382d820b01218a80ed7788b05ef8aa3` · **Bytes:** 21287

### `kernel/src/arch/x86_64/timer.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ timer ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the timer subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `4a331a996f5725e8fc9f4108680820b81209032a` · **Bytes:** 5435

### `kernel/src/boot_guard.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ boot_guard ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the boot_guard subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `79526c6fb0eed52ecb95db471cd97ca94ded1cd5` · **Bytes:** 2896

### `kernel/src/boot_phase.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ boot_phase ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the boot_phase subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `745378b4b31777a224e0fd97bfde3c3451d987c1` · **Bytes:** 1996

### `kernel/src/boot_state.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ boot_state ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the boot_state subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `367a290ed785422d147e8a3972fe5c0543bc56e5` · **Bytes:** 371

### `kernel/src/cell.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ cell ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the cell subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `e9ff2e8f2f6e27235d5b786a94fd98745e8da7b8` · **Bytes:** 70646

### `kernel/src/compat/android.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ android ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the android subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `8b7dc49894f38c73e968272de5ae6414224fe660` · **Bytes:** 5996

### `kernel/src/compat/linux.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `f05055bdb8f5f5082be7ebe0639e865f9b7f371f` · **Bytes:** 13185

### `kernel/src/compat/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `f8754efea52da1a9274c0af73a103c9c5fb2656f` · **Bytes:** 115

### `kernel/src/compat/windows.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ windows ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the windows subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `490e72a2ef66d72a0278fb52faed4d3152047701` · **Bytes:** 12930

### `kernel/src/compat/wlin.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ wlin ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the wlin subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `8ef8b7530c1c460e3285938eb309d9515e48506d` · **Bytes:** 3949

### `kernel/src/continuum/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `71cae04ad8740936c848f938003ef610eaa185fe` · **Bytes:** 4118

### `kernel/src/device/access.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ access ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the access subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `b1dc55026066e33a5e6bf6b640c561d99309b91b` · **Bytes:** 5461

### `kernel/src/device/binding.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ binding ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the binding subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `3e0d30e8433c74900e4ee02fb8e62dbb86816b39` · **Bytes:** 9400

### `kernel/src/device/lifecycle.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ lifecycle ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the lifecycle subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `7ff52b8f798c10ab77ba85ff971cfb635d41c906` · **Bytes:** 3993

### `kernel/src/device/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `49bacc576e180103fe3103bddb0a321cc331987b` · **Bytes:** 4318

### `kernel/src/drivers/android.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ android ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the android subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `c03540e5f82b2451d655f68a0a92b1c34b35d089` · **Bytes:** 7744

### `kernel/src/drivers/bus.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ bus ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the bus subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `a8afe3cd60c921470b07dabb84fe215306874008` · **Bytes:** 2192

### `kernel/src/drivers/compat.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ compat ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the compat subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `6917e636cbc9d58783e40a619f840d423319bc7c` · **Bytes:** 5372

### `kernel/src/drivers/contract.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ contract ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the contract subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `7d8463884fd4604f8fd3858be62e00b9d53fd2ca` · **Bytes:** 7384

### `kernel/src/drivers/core.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ core ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the core subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `c7884018adce97380f3f29ff9af2e7bfc0702c21` · **Bytes:** 11143

### `kernel/src/drivers/hal_registers.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ hal_registers ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the hal_registers subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `3c79bef1cb0cb2ac0375d14a6b48da07c89c773a` · **Bytes:** 3720

### `kernel/src/drivers/installer.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ installer ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the installer subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `d662416c6c44f5a718368613a6f0f3626a89e111` · **Bytes:** 1297

### `kernel/src/drivers/learning.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ learning ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the learning subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `0ea9dc546c01ba669691fee0ce03379c29cae1c3` · **Bytes:** 3004

### `kernel/src/drivers/linux_activation_rollback.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_activation_rollback ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_activation_rollback subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `6310eeb0c9d3149448b8e31f4555fcd40421967c` · **Bytes:** 1992

### `kernel/src/drivers/linux_activation.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_activation ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_activation subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `2d2b5a326c68ca281ee93c106a4604f9f3737ac0` · **Bytes:** 2224

### `kernel/src/drivers/linux_dependency_graph.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_dependency_graph ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_dependency_graph subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `83f92727fd51670fa4e353d4f61c990a6f4cf76b` · **Bytes:** 2568

### `kernel/src/drivers/linux_dependency_multi_instance.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_dependency_multi_instance ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_dependency_multi_instance subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `bef15287ea25ab75f5641bea7db8f1e086c72269` · **Bytes:** 3209

### `kernel/src/drivers/linux_dependency_order.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_dependency_order ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_dependency_order subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `6650ed8bf8f46dd44117134c7507dbf2b487965c` · **Bytes:** 3805

### `kernel/src/drivers/linux_dependency.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_dependency ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_dependency subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `12540173b3638499fa718d085d637ea468488ecf` · **Bytes:** 2524

### `kernel/src/drivers/linux_driver_execution_guard.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_driver_execution_guard ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_driver_execution_guard subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `dcf881d45bf1e948b44da44842cfd64a6520652f` · **Bytes:** 2691

### `kernel/src/drivers/linux_driver_health.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_driver_health ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_driver_health subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `8a0c14c0a4ffc91262e84d921c9dea9e117be39a` · **Bytes:** 4031

### `kernel/src/drivers/linux_driver_ops.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_driver_ops ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_driver_ops subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `448a6588803e6a35de30d4d6709b66925b08fbe6` · **Bytes:** 2460

### `kernel/src/drivers/linux_driver_registry.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_driver_registry ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_driver_registry subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `2462b8f3972213a8560f6a36d0805f8a2aaa38bc` · **Bytes:** 5840

### `kernel/src/drivers/linux_driver_resource_binding.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_driver_resource_binding ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_driver_resource_binding subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `4943964a95887d082aa1fe989e60262a44368e16` · **Bytes:** 4240

### `kernel/src/drivers/linux_driver_supervisor.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_driver_supervisor ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_driver_supervisor subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `adc902f1cbd795931f1c18f71b5d88a2e1b73a71` · **Bytes:** 4227

### `kernel/src/drivers/linux_fault_impact.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_fault_impact ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_fault_impact subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `d73d721206e82aded415108ced804254ce7613b5` · **Bytes:** 4900

### `kernel/src/drivers/linux_fault_recovery.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_fault_recovery ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_fault_recovery subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `5b4ac066008db587b2e79b908f43ebbe4d9b22d1` · **Bytes:** 3657

### `kernel/src/drivers/linux_install.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_install ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_install subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `2719c51f6aa44c76fcd51ca22f7e40728a27e53f` · **Bytes:** 2189

### `kernel/src/drivers/linux_multi_instance.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_multi_instance ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_multi_instance subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `156775878bde344d2b0c33e9555d1ec4e82e0680` · **Bytes:** 4453

### `kernel/src/drivers/linux_package.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_package ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_package subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `314fb6e72d84726bd64b1955cf7f152cff2ead74` · **Bytes:** 2176

### `kernel/src/drivers/linux_recovery_pipeline.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_recovery_pipeline ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_recovery_pipeline subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `611b90db9f59c974097ae306a930c3c96ddf0468` · **Bytes:** 3936

### `kernel/src/drivers/linux_resolver.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_resolver ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_resolver subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `cb92c25578d0b575086d70305e1cc67935c4aa5f` · **Bytes:** 1644

### `kernel/src/drivers/linux_resource_manager.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_resource_manager ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_resource_manager subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `d906fae169e9289486a94ae6ec043c7da5d346ab` · **Bytes:** 4359

### `kernel/src/drivers/linux_resource_transaction.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_resource_transaction ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_resource_transaction subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `4d0c3477dbd24229a9b70788dd29b0b29c9bc0a9` · **Bytes:** 4064

### `kernel/src/drivers/linux_runtime.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_runtime ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_runtime subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `6ff6b1d09cbb175a7602f1ee2c01d3d8f49c52a2` · **Bytes:** 2518

### `kernel/src/drivers/linux_transaction_bridge.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_transaction_bridge ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_transaction_bridge subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `75fdd31f5322e7a17e82f06956be66f6a2b9ebe8` · **Bytes:** 7057

### `kernel/src/drivers/linux_transaction_graph.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_transaction_graph ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_transaction_graph subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `2976c3b2a4e6f93aefe1a669ec69c6f0b19d7fcd` · **Bytes:** 4442

### `kernel/src/drivers/linux_transaction_guard.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_transaction_guard ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_transaction_guard subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `c889c6c6f8188e028eea228b0d149b65b5674a2d` · **Bytes:** 3664

### `kernel/src/drivers/linux_transaction_orchestrator.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_transaction_orchestrator ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_transaction_orchestrator subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `0ef462e4295f236ccd7020250657380d51519ebd` · **Bytes:** 4567

### `kernel/src/drivers/linux_transaction.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux_transaction ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux_transaction subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `83860223f6b54967e51786b27ab1d5666fa2bc1b` · **Bytes:** 2809

### `kernel/src/drivers/linux.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ linux ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the linux subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `5a26ba0e6944e5d2ca113b0c81dae4c8bbf043c8` · **Bytes:** 3855

### `kernel/src/drivers/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `fddb2d30563d3225664ee7169738842ccd4d5efa` · **Bytes:** 5417

### `kernel/src/drivers/pci_virtio_probe.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ pci_virtio_probe ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the pci_virtio_probe subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `bb15164256e4de865c3f5d08370ecc0e5eaa7426` · **Bytes:** 5872

### `kernel/src/drivers/pci.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ pci ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the pci subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `0a5ae22d98bdd625d30d642a0aae4af6a645dc34` · **Bytes:** 9623

### `kernel/src/drivers/product_gate.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ product_gate ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the product_gate subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `3b2130f6af79f3cb02b7e3f9f78c9283ac60fb8e` · **Bytes:** 2010

### `kernel/src/drivers/ps2.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ ps2 ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the ps2 subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `e3cb8f2efd1a69c4fa522164b429f8091a89a701` · **Bytes:** 14324

### `kernel/src/drivers/registry.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ registry ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the registry subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `07c5f59a3d3ade70e4aad8bc8c9292be39443940` · **Bytes:** 2056

### `kernel/src/drivers/universal.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ universal ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the universal subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `3395f1d461bb2a14a29a4ada03cd8755de35fe7a` · **Bytes:** 4336

### `kernel/src/drivers/virtio_block.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ virtio_block ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the virtio_block subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `b5afde89627b50c8b9b1ee0e7cd1169acac32a43` · **Bytes:** 12757

### `kernel/src/drivers/virtio_pci.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ virtio_pci ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the virtio_pci subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `b58ec22b54da1f28b62f6db7118b2a11ea3bf013` · **Bytes:** 6859

### `kernel/src/drivers/virtio.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ virtio ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the virtio subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `cae4073f18b17eea380987860e5453e783cc1e97` · **Bytes:** 14232

### `kernel/src/drivers/windows.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ windows ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the windows subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `50b55a6771a5a9d16551c0b53b01307c48ec19c8` · **Bytes:** 7744

### `kernel/src/engineering_contracts.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ engineering_contracts ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the engineering_contracts subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `cc2089996066c631589df18a1b6822e8b66c81d3` · **Bytes:** 21479

### `kernel/src/entry.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ entry ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the entry subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `046ff5c81c2d67370ca27f95861f3b76670dea77` · **Bytes:** 17602

### `kernel/src/execution_core.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ execution_core ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the execution_core subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `fff70daf0abecbdfee53cb80276e69aebd334701` · **Bytes:** 15319

### `kernel/src/formats/asd.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ asd ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the asd subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `401f0171b1f47f9b10f7b3a977a529f82407e95d` · **Bytes:** 3366

### `kernel/src/formats/awos.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ awos ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the awos subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `3cab07a8acc120ae746973924796c94ec34a7b06` · **Bytes:** 3541

### `kernel/src/formats/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `d640a336524deb4a41073aa145470785323ae063` · **Bytes:** 249

### `kernel/src/formats/validation.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ validation ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the validation subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `b06e71564ae7f6a478a0036cd2a8cfbdfdcdaf81` · **Bytes:** 839

### `kernel/src/interrupts.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ interrupts ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the interrupts subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `f59907ffcb8077c614fb1e0b3fea4828b3df8428` · **Bytes:** 710

### `kernel/src/ipc/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `da1ea559c26bc59c163e27e5e14076b62c5d440d` · **Bytes:** 8083

### `kernel/src/ipc/transport.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ transport ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the transport subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `7e007ccd1586218e5bef436ae7bd8a61bc1861bf` · **Bytes:** 7734

### `kernel/src/lib.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ lib ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the lib subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `a876e4b238be3a27efc5751dfe8f2eb15d7f0daf` · **Bytes:** 1294

### `kernel/src/logging/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `648a982a09ce7ec1d38b4406c1ebcdf96c04ec08` · **Bytes:** 2755

### `kernel/src/memory/address_space.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ address_space ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the address_space subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `5b9d48e5a61338611b9936ed733d72586748d184` · **Bytes:** 14865

### `kernel/src/memory/address.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ address ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the address subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `91df7842fb0821d78001e7aaca15514c0926ba56` · **Bytes:** 3200

### `kernel/src/memory/allocator.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ allocator ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the allocator subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `9195f67c48f115a46056dc1112007fd633b30e29` · **Bytes:** 4233

### `kernel/src/memory/boot_direct_map.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ boot_direct_map ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the boot_direct_map subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `8d6bcfb27aa6b833dd2fb7b0effc6c1a36a533c0` · **Bytes:** 11465

### `kernel/src/memory/boot_mapper.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ boot_mapper ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the boot_mapper subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `ce7220b20a16f7d7a7ea2feeec7a48f8429b1a91` · **Bytes:** 2776

### `kernel/src/memory/boot_reserve.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ boot_reserve ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the boot_reserve subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `d543a4203c7400f2d662054d951345bdddb8a45c` · **Bytes:** 17252

### `kernel/src/memory/frame.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ frame ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the frame subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `037166c69a798f68682043aef91c508fe4f6514d` · **Bytes:** 32284

### `kernel/src/memory/kernel_map.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ kernel_map ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the kernel_map subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `81b06a378a6411b8db3ba24a406f36610346d82d` · **Bytes:** 13672

### `kernel/src/memory/kernel_page_table_build.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ kernel_page_table_build ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the kernel_page_table_build subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `1acd51442aac2667c5e7e7706eeb785db6c8151d` · **Bytes:** 34766

### `kernel/src/memory/mapper.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mapper ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mapper subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `05832c4df6d0b9ba252b5688d807811a54857c73` · **Bytes:** 2445

### `kernel/src/memory/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `ff1e9fe31628b76fc2cf743593adfe82f3594da5` · **Bytes:** 2710

### `kernel/src/memory/page_table_build.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ page_table_build ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the page_table_build subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `e4e514da1e4715c4cd61fe331be6f340d58ac5ab` · **Bytes:** 30722

### `kernel/src/memory/paging.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ paging ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the paging subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `d3267238b423c885703a4cb846bd40640437fbeb` · **Bytes:** 5805

### `kernel/src/memory/physical_tables.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ physical_tables ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the physical_tables subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `a48a9bd00d7c4b0ad9579c9238cc3f239680fd25` · **Bytes:** 22799

### `kernel/src/memory/physical.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ physical ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the physical subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `7a41e252ad0ddec2c97051288aa879cb9a53632f` · **Bytes:** 4680

### `kernel/src/memory/region.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ region ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the region subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `780bd405e2a0bf3340a41f5e03eebdc0490ce630` · **Bytes:** 571

### `kernel/src/memory/root_validation.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ root_validation ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the root_validation subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `87d309961f0757e7efa44464238aa329fe1c34cf` · **Bytes:** 21511

### `kernel/src/memory/table_arena.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ table_arena ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the table_arena subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `1cd485459cb4f2290048a4cc75aefa1c48ef2b22` · **Bytes:** 32692

### `kernel/src/memory/table_frames.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ table_frames ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the table_frames subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `0fdadfb79f371e02e840d8f23449ccfa561df65d` · **Bytes:** 23742

### `kernel/src/memory/user_copy.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ user_copy ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the user_copy subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `5b061dc3c3d2f68566325563619d360d30fd68b7` · **Bytes:** 13507

### `kernel/src/memory/x86_64.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ x86_64 ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the x86_64 subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `157986c3c6e8c1976a30b7a54497eba310c10645` · **Bytes:** 3397

### `kernel/src/net/arp.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ arp ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the arp subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `af5505d60cc702b276d193ee30f588fee66bee6c` · **Bytes:** 6987

### `kernel/src/net/ipv4.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ ipv4 ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the ipv4 subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `009a852eba86a6e79c15870db00068e9897115f4` · **Bytes:** 2688

### `kernel/src/net/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `d8c004af0582a47838213f31b54fd515bb79e5f7` · **Bytes:** 6782

### `kernel/src/net/policy.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ policy ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the policy subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `915273040f6ea0660eb0c035400f3851f548aada` · **Bytes:** 4924

### `kernel/src/net/transport.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ transport ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the transport subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `0388a348ae38aa1f7effdbe85730a21658d760ce` · **Bytes:** 5008

### `kernel/src/platform.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ platform ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the platform subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `013503175c56fd1f9b8a0c9aeb38ef3e83e21962` · **Bytes:** 1896

### `kernel/src/platform/pit.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ pit ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the pit subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `aacdb24f061d7f16c01c66c32d220d84de268c3f` · **Bytes:** 1331

### `kernel/src/process/context_switch_abi.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ context_switch_abi ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the context_switch_abi subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `ddf9cfcc532cb0360c83be72e4d015f2182c8a7d` · **Bytes:** 2343

### `kernel/src/process/context_switch.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ context_switch ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the context_switch subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `9bbcfcc33dd23fe35ae7c5ab3c19868b4df44394` · **Bytes:** 8123

### `kernel/src/process/context.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ context ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the context subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `b658d9256eb48c1ce75b2154c3092d1d68394f88` · **Bytes:** 2083

### `kernel/src/process/dispatch_runtime.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ dispatch_runtime ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the dispatch_runtime subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `106eed1b34908df1da98caeff1a1f31e1104c7c9` · **Bytes:** 764

### `kernel/src/process/dispatch.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ dispatch ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the dispatch subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `71345e5e315aaad89275d01944ce688ca7d04f28` · **Bytes:** 1232

### `kernel/src/process/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `279785e4f29c3ce3491aa9f5531d1b623a0b4ebf` · **Bytes:** 44111

### `kernel/src/process/scheduler.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ scheduler ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the scheduler subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `3bd640ac8e1a1a2d2b47bd30f666eefe8ebb2078` · **Bytes:** 9781

### `kernel/src/process/x86_64_backend.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ x86_64_backend ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the x86_64_backend subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `2b69fcdf538af7e356f48c8595ac26358f1a396b` · **Bytes:** 1229

### `kernel/src/process/x86_64_switch.S`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `47a79665a2e66053c35dc8af388ad1c37a46bb1a` · **Bytes:** 1912

### `kernel/src/runtime/end_user.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ end_user ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the end_user subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `8259209608e0e31deb4c0245c1bf119bf1bcb096` · **Bytes:** 12916

### `kernel/src/runtime/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `64017ff1454a316f215f7533b2542e1eeeca2164` · **Bytes:** 1626

### `kernel/src/scheduler/clock.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ clock ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the clock subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `e5ebd7553c9afe7161796d9bf474215015eac2d9` · **Bytes:** 712

### `kernel/src/scheduler/context.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ context ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the context subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `f03a9da05f5fc145272d119101e75cf92f083b37` · **Bytes:** 2252

### `kernel/src/scheduler/dispatch.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ dispatch ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the dispatch subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `0aceea12b4ea0b4c178b97ae7e060fe01c502f6a` · **Bytes:** 2149

### `kernel/src/scheduler/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `9c678b2ed219a7055772d9c6de80b5d6076ac50b` · **Bytes:** 9041

### `kernel/src/scheduler/preemptive.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ preemptive ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the preemptive subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `2a257317c09f69a059f3f077398ba501c7a9fc37` · **Bytes:** 17534

### `kernel/src/scheduler/priority.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ priority ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the priority subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `20ed6dd4d4dd8afbfc94d1be1d3729445d889535` · **Bytes:** 3216

### `kernel/src/security/capability.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ capability ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the capability subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `406a45ed879a4cb51e3f12e059e80bb7f5ff64c9` · **Bytes:** 6472

### `kernel/src/security/intent.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ intent ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the intent subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `546b5c83c02f96a7339d18398d7212cc83810c13` · **Bytes:** 2129

### `kernel/src/security/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `a3aa73bd8b47b91390365dd912503c567c235448` · **Bytes:** 352

### `kernel/src/security/policy.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ policy ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the policy subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `365343a08e1d85c128ac3570f5e5d6752a7e6056` · **Bytes:** 1298

### `kernel/src/security/provenance.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ provenance ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the provenance subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `5631534d16323495b61ba628869fd583f4aea638` · **Bytes:** 2674

### `kernel/src/security/rate_limit.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ rate_limit ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the rate_limit subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `fac88b708198866fba9533187514dc8d66595e89` · **Bytes:** 1271

### `kernel/src/service_registry.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ service_registry ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the service_registry subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `98b5a7fb522d0fd52695a5093942b89465da4659` · **Bytes:** 4683

### `kernel/src/service.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ service ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the service subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `55ba40c2863c8eb651bf994245159cc2cb740187` · **Bytes:** 4201

### `kernel/src/storage/gpt.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ gpt ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the gpt subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `94dfc3dcc6a210faae5d41e0c362a2eedd5fb2ad` · **Bytes:** 7949

### `kernel/src/storage/journal.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ journal ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the journal subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `04b0cb834ced8f1371583b4ab5778288015cc77c` · **Bytes:** 3538

### `kernel/src/storage/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `46e8c18e1dceb033f527c828d21521a3e28a268e` · **Bytes:** 7383

### `kernel/src/storage/ramdisk.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ ramdisk ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the ramdisk subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `ef28d7fe6be673a102602b8d321796a4bc0d083a` · **Bytes:** 3993

### `kernel/src/storage/vfs.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ vfs ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the vfs subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `4b4f85816deccc27de12cfc9f0639b1653120887` · **Bytes:** 12324

### `kernel/src/sync/spinlock.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ spinlock ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the spinlock subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `c9ee942081e222270a5a1a5feabdef076045cc37` · **Bytes:** 515

### `kernel/src/syscall/abi.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ abi ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the abi subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `dd75940b4a7ece8109b23f1eaa04bbd916942fee` · **Bytes:** 670

### `kernel/src/syscall/dispatch.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ dispatch ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the dispatch subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `de18b2a6ddc0f56d4c4a54e1d30e07536cbb11bf` · **Bytes:** 3975

### `kernel/src/syscall/entry.S`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `811fbe190a689f518bd881c3c7006f479eee936d` · **Bytes:** 1201

### `kernel/src/syscall/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `96655b88f88af57b3da5a1b09b649c9f738c7e08` · **Bytes:** 3720

### `kernel/src/system_contract.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ system_contract ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the system_contract subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `509537ebfdcd6223cdd913eff1b9aeba64279e75` · **Bytes:** 7918

### `kernel/src/time/mod.rs`
- **HY:** CellKernel միջուկի Rust աղբյուր՝ mod ենթահամակարգի համար։ Կոնկրետ վարքը պետք է հաստատել ֆունկցիաների և թեստերի ընթերցմամբ։
- **EN:** CellKernel Rust source for the mod subsystem. Exact behavior must be established from functions and tests.
- **Blob:** `121e8affc0319567b14308a2f4b34c0635640e1d` · **Bytes:** 1428

### `LICENSE`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `0ad25db4bd1d86c452db3f9602ccdbe172438f52` · **Bytes:** 34523

### `PRODUCT_READINESS.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `04ca47fa9fe63ebf1b5b55afc572073649159e65` · **Bytes:** 10968

### `PROGRESS_REPORT_2026-11-02.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `7714c29754641c92913da841adb54ecaa696ea26` · **Bytes:** 10019

### `PROJECT_STATUS.md`
- **HY:** Տեխնիկական փաստաթուղթ կամ նախագծային գրառում։
- **EN:** Technical documentation or project note.
- **Blob:** `e1f2b9367941ee1d619053a4ae7c7096574c2e7d` · **Bytes:** 15554

### `README.md`
- **HY:** Նախագծի պաշտոնական նկարագրությունը, նպատակը, գործարկման հրահանգները և սահմանափակումները։
- **EN:** Primary project overview, purpose, setup instructions, and limitations.
- **Blob:** `b6c778fc54d3c74114b0a6f18d8acfeee1b00c36` · **Bytes:** 5811

### `rust-toolchain.toml`
- **HY:** Կարգավորման ֆայլ՝ build/runtime/tooling վարքը սահմանելու համար։
- **EN:** Configuration file defining build, runtime, or tooling behavior.
- **Blob:** `02b158269bf10fc52be90ffc285e117b4878f662` · **Bytes:** 174

### `scripts/branch-integration-audit.sh`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `0b9c9cfe5125427834a9e06301131381355ac438` · **Bytes:** 3832

### `scripts/build-images.sh`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `3ac08b8f777bdba2d2c0d0fa538aed83f56a66e8` · **Bytes:** 119

### `scripts/build-iso.sh`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `8565ef958890bcbc7b703f345a00c8ecfbe9d141` · **Bytes:** 1351

### `scripts/make_images.py`
- **HY:** Օժանդակ կամ տվյալների ֆայլ․ դերը պետք է հաստատել հղումներով և օգտագործման կետերով։
- **EN:** Supporting or data file; its role should be confirmed from references and call sites.
- **Blob:** `29a24682f3743977169f4eea35c46c77f1ed187d` · **Bytes:** 16988

### `scripts/test-branch-integration-audit.sh`
- **HY:** Թեստային ֆայլ՝ համապատասխան վարքի կամ regression պայմանների ստուգման համար։
- **EN:** Test file validating the corresponding behavior or regression conditions.
- **Blob:** `4f5844516af75667857ea3541cfc918133fd9f06` · **Bytes:** 4992

### `services/appd/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `947f389c5f9ad5bd2be562fae27197322b19bb45` · **Bytes:** 177

### `services/appd/src/awos.rs`
- **HY:** Rust source մոդուլ՝ awos անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named awos; exact APIs and side effects must be covered by the line guide.
- **Blob:** `37e5bc09d73c7a7ebb17e2e628f9910db67cdc98` · **Bytes:** 18208

### `services/appd/src/catalog.rs`
- **HY:** Rust source մոդուլ՝ catalog անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named catalog; exact APIs and side effects must be covered by the line guide.
- **Blob:** `ca3e26421b5788bb121657f77574e62e5b3f3732` · **Bytes:** 1839

### `services/appd/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `643a7015618028296fa606b1f043b65bff4436ee` · **Bytes:** 4861

### `services/ayui/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `5b3f77f553d2eabf8edf4fd8671656a23fce41b5` · **Bytes:** 124

### `services/ayui/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `d9ae674a24e9d2964b8ef5605ec89317fa2265c8` · **Bytes:** 45696

### `services/cellnetd/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `b1844d494bd14b206d28df674619ffbb73d458d6` · **Bytes:** 152

### `services/cellnetd/src/caps.rs`
- **HY:** Rust source մոդուլ՝ caps անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named caps; exact APIs and side effects must be covered by the line guide.
- **Blob:** `4dd27354a5e68d20f445b04af4cd53e987b83630` · **Bytes:** 17208

### `services/cellnetd/src/directory.rs`
- **HY:** Rust source մոդուլ՝ directory անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named directory; exact APIs and side effects must be covered by the line guide.
- **Blob:** `a6b05e1b4efef373164d34b458b49360cf99414f` · **Bytes:** 7447

### `services/cellnetd/src/fabric.rs`
- **HY:** Rust source մոդուլ՝ fabric անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named fabric; exact APIs and side effects must be covered by the line guide.
- **Blob:** `92d638ec23c1d1a427c0aeec3456804d74618cdc` · **Bytes:** 53934

### `services/cellnetd/src/fabric/tests.rs`
- **HY:** Թեստային ֆայլ՝ համապատասխան վարքի կամ regression պայմանների ստուգման համար։
- **EN:** Test file validating the corresponding behavior or regression conditions.
- **Blob:** `855e122a54a9ae09e750967b3bdab39c04101095` · **Bytes:** 32566

### `services/cellnetd/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `858d8c03135876342c0f4234933682d87b5d59c3` · **Bytes:** 8249

### `services/cellnetd/src/session.rs`
- **HY:** Rust source մոդուլ՝ session անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named session; exact APIs and side effects must be covered by the line guide.
- **Blob:** `08bcb3dab8e187b88c475c79df7e6b6c6130c4d3` · **Bytes:** 12052

### `services/cellnetd/src/wire.rs`
- **HY:** Rust source մոդուլ՝ wire անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named wire; exact APIs and side effects must be covered by the line guide.
- **Blob:** `503ffdf18c0cc113c9bbac9018c8ae44b0ff19ee` · **Bytes:** 13718

### `services/driverd/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `9eaec9b622bc108c9953fc8a508aef2a84b36788` · **Bytes:** 183

### `services/driverd/README.md`
- **HY:** Այս ենթաբաժնի տեղային ուղեցույցը և դրա օգտագործման պայմանները։
- **EN:** Local guide and usage notes for this subcomponent.
- **Blob:** `119123391e3b747656f3f2e088c7ccd1c2e77a01` · **Bytes:** 2137

### `services/driverd/src/access.rs`
- **HY:** Rust source մոդուլ՝ access անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named access; exact APIs and side effects must be covered by the line guide.
- **Blob:** `30ca1f1709de4f7b59d98911a063997e66141879` · **Bytes:** 3927

### `services/driverd/src/acpi_root.rs`
- **HY:** Rust source մոդուլ՝ acpi_root անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named acpi_root; exact APIs and side effects must be covered by the line guide.
- **Blob:** `0478a81bf2062985197f2109b72c23239e0f8822` · **Bytes:** 3365

### `services/driverd/src/acpi.rs`
- **HY:** Rust source մոդուլ՝ acpi անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named acpi; exact APIs and side effects must be covered by the line guide.
- **Blob:** `b8a4483a1dcd0e328e764c81a5a7785a4428fa76` · **Bytes:** 3639

### `services/driverd/src/apic.rs`
- **HY:** Rust source մոդուլ՝ apic անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named apic; exact APIs and side effects must be covered by the line guide.
- **Blob:** `e012c881d75ce5c9de35e971c1fbd4249bb412f0` · **Bytes:** 2178

### `services/driverd/src/asd.rs`
- **HY:** Rust source մոդուլ՝ asd անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named asd; exact APIs and side effects must be covered by the line guide.
- **Blob:** `9b1b6e77b50a7a23568228ffb75748c85e5ac39d` · **Bytes:** 14415

### `services/driverd/src/catalog.rs`
- **HY:** Rust source մոդուլ՝ catalog անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named catalog; exact APIs and side effects must be covered by the line guide.
- **Blob:** `760fd792b45e889a2f8a2331565b4f43e81a8d29` · **Bytes:** 3819

### `services/driverd/src/contract.rs`
- **HY:** Rust source մոդուլ՝ contract անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named contract; exact APIs and side effects must be covered by the line guide.
- **Blob:** `767ad08549f7caded5267f98b2b42148e074320f` · **Bytes:** 8336

### `services/driverd/src/dependency.rs`
- **HY:** Rust source մոդուլ՝ dependency անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named dependency; exact APIs and side effects must be covered by the line guide.
- **Blob:** `7522c800851c211a8b3cc77c8a93d2b707c49531` · **Bytes:** 6361

### `services/driverd/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `d838967fd2b1c7a36c3a63ea000f4e3f3ac55d61` · **Bytes:** 3116

### `services/driverd/src/pci_x86.rs`
- **HY:** Rust source մոդուլ՝ pci_x86 անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named pci_x86; exact APIs and side effects must be covered by the line guide.
- **Blob:** `fd3d763cd22170240befd5b6de980959dbf53d6f` · **Bytes:** 1496

### `services/driverd/src/pci.rs`
- **HY:** Rust source մոդուլ՝ pci անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named pci; exact APIs and side effects must be covered by the line guide.
- **Blob:** `7bcbcce72e1c135bc1af10a74a9e9ad0474d07a0` · **Bytes:** 8434

### `services/driverd/src/protocol.rs`
- **HY:** Rust source մոդուլ՝ protocol անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named protocol; exact APIs and side effects must be covered by the line guide.
- **Blob:** `180751b5fe17c4d2e928e93a15328e9411e91740` · **Bytes:** 860

### `services/driverd/src/reference.rs`
- **HY:** Rust source մոդուլ՝ reference անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named reference; exact APIs and side effects must be covered by the line guide.
- **Blob:** `7601fa0891d572a3ba0e421fa7cf8b3c8c856f79` · **Bytes:** 3893

### `services/driverd/src/registry.rs`
- **HY:** Rust source մոդուլ՝ registry անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named registry; exact APIs and side effects must be covered by the line guide.
- **Blob:** `23339360cf864428c6bb5569a6fb97468bb08b96` · **Bytes:** 3828

### `services/driverd/src/supervisor.rs`
- **HY:** Rust source մոդուլ՝ supervisor անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named supervisor; exact APIs and side effects must be covered by the line guide.
- **Blob:** `8acc26372292e692789ed23285ad906fee835962` · **Bytes:** 6693

### `services/driverd/src/virtio.rs`
- **HY:** Rust source մոդուլ՝ virtio անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named virtio; exact APIs and side effects must be covered by the line guide.
- **Blob:** `c6f0ac889b6efcef32fab0f965b28887f654a43e` · **Bytes:** 5435

### `services/identityd/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `d2a91fbfc3704b620078cb7113ee4ba5919ea510` · **Bytes:** 111

### `services/identityd/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `ff381471298043ebd54ab9c71fe7851d452ea747` · **Bytes:** 4119

### `services/initd/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `22dbd1964e9ff7488b4219f8d5452802e138c48c` · **Bytes:** 107

### `services/initd/src/core.rs`
- **HY:** Rust source մոդուլ՝ core անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named core; exact APIs and side effects must be covered by the line guide.
- **Blob:** `bcba7dddfdc397cf9322e014b27c5b8eae5f617d` · **Bytes:** 9019

### `services/initd/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `475e72f8ec600305eee489b0c045b43c288c3677` · **Bytes:** 11191

### `services/netd/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `c1b415e97a946afd1cbffe14f9576c4564cce1dd` · **Bytes:** 106

### `services/netd/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `ed3ed91bf8d70a63acb9b4caeb2513a7db1d025e` · **Bytes:** 9707

### `services/nexus/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `8611c14adef7ab2190bcb21618ba27ccd125b673` · **Bytes:** 107

### `services/nexus/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `020e758c4b36034757c576b84edbad056e5a9db8` · **Bytes:** 9351

### `services/platformd/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `a32b052bf695e7e936fdf5ebb6b2ac82a59fded2` · **Bytes:** 84

### `services/platformd/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `8c177abb75bd11553a4cab7906e49d28e8dad3e9` · **Bytes:** 10815

### `services/securityd/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `6eed466cad2cc41416ef920febc499edb9ad7214` · **Bytes:** 527

### `services/securityd/src/crypto.rs`
- **HY:** Rust source մոդուլ՝ crypto անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named crypto; exact APIs and side effects must be covered by the line guide.
- **Blob:** `22f8a0a172cc94ad675208b5006e3da080133731` · **Bytes:** 10664

### `services/securityd/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `b150a624415419b3401fe14c37e97ae8038ba196` · **Bytes:** 9598

### `services/storaged/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `783409c1a2735abfe8cf3845f37f77a2ca10762b` · **Bytes:** 110

### `services/storaged/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `cd0f8c07b1f955893d0cbbd7ee78e1c031065304` · **Bytes:** 18429

### `services/update/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `bca7eacc2dc33e81d75a724e3e7a7dd5eb7e4527` · **Bytes:** 92

### `services/update/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `e9bf83c47c0deb6205205fba03cbab2a49d0fe92` · **Bytes:** 7581

### `services/update/src/transaction.rs`
- **HY:** Rust source մոդուլ՝ transaction անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named transaction; exact APIs and side effects must be covered by the line guide.
- **Blob:** `bcd33d1b0029999b391268b239bccdc79f900744` · **Bytes:** 1374

### `src/arch/aarch64.rs`
- **HY:** Rust source մոդուլ՝ aarch64 անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named aarch64; exact APIs and side effects must be covered by the line guide.
- **Blob:** `2b1a69a0d00fc24b9e53d00721fc0ebd6fe1a348` · **Bytes:** 690

### `src/arch/mod.rs`
- **HY:** Rust source մոդուլ՝ mod անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named mod; exact APIs and side effects must be covered by the line guide.
- **Blob:** `c6b6b04189c2102b461a98a6f11e366e0a740c72` · **Bytes:** 596

### `src/arch/riscv.rs`
- **HY:** Rust source մոդուլ՝ riscv անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named riscv; exact APIs and side effects must be covered by the line guide.
- **Blob:** `736843c517cc4edc5da965d92d1cb50bd8c15d06` · **Bytes:** 627

### `src/arch/x86_64.rs`
- **HY:** Rust source մոդուլ՝ x86_64 անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named x86_64; exact APIs and side effects must be covered by the line guide.
- **Blob:** `f1ceeec67675238eceed292e9b06b1b2e86cdce9` · **Bytes:** 787

### `src/awosa.rs`
- **HY:** Rust source մոդուլ՝ awosa անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named awosa; exact APIs and side effects must be covered by the line guide.
- **Blob:** `011f9bf293582ed7d8924d9f37365c822e3c9db5` · **Bytes:** 844

### `src/ipc.rs`
- **HY:** Rust source մոդուլ՝ ipc անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named ipc; exact APIs and side effects must be covered by the line guide.
- **Blob:** `7bbe0eef3f3dd4d3e8bb59fd2dc5b6ac73865d40` · **Bytes:** 794

### `src/main.rs`
- **HY:** Rust source մոդուլ՝ main անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named main; exact APIs and side effects must be covered by the line guide.
- **Blob:** `6c492d20b467f84fd1f928af144565885c5d7400` · **Bytes:** 456

### `src/memory/mod.rs`
- **HY:** Rust source մոդուլ՝ mod անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named mod; exact APIs and side effects must be covered by the line guide.
- **Blob:** `79956aa05a2b57dffc3c44859bb0b0ba97eacec8` · **Bytes:** 1392

### `tests/product-core/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `9d633738357b9d0c7a1169c3489ab8e09a4afdd2` · **Bytes:** 744

### `tests/product-core/src/lib.rs`
- **HY:** Թեստային ֆայլ՝ համապատասխան վարքի կամ regression պայմանների ստուգման համար։
- **EN:** Test file validating the corresponding behavior or regression conditions.
- **Blob:** `a1bfd6d24382cd78e94ff39bd321a6682f9df7ee` · **Bytes:** 44933

### `tools/aosin-gui/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `4ebc9321d129af4515e2d1d3a21358dd6fae972c` · **Bytes:** 124

### `tools/aosin-gui/src/main.rs`
- **HY:** Rust source մոդուլ՝ main անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named main; exact APIs and side effects must be covered by the line guide.
- **Blob:** `dc9d981e8a6d5c3014a32fad2955c3101ee76529` · **Bytes:** 32814

### `tools/awe-builder/src/main.rs`
- **HY:** Rust source մոդուլ՝ main անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named main; exact APIs and side effects must be covered by the line guide.
- **Blob:** `fd724ab5d06dda200cd48240a062613343938bd8` · **Bytes:** 2524

### `tools/awe-cli/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `2423178087508faf5b926dac39fa8d59d1aeee82` · **Bytes:** 121

### `tools/awe-cli/src/main.rs`
- **HY:** Rust source մոդուլ՝ main անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named main; exact APIs and side effects must be covered by the line guide.
- **Blob:** `e16e2a6b903ad1e680dc79c01a47569c766aebeb` · **Bytes:** 16412

### `tools/awescript/Cargo.toml`
- **HY:** Rust փաթեթի/workspace-ի մանիֆեստը՝ crate-եր, կախվածություններ և build կարգավորումներ։
- **EN:** Rust package/workspace manifest defining crates, dependencies, and build settings.
- **Blob:** `e136d575c5b379d6ad8cfc9b59606bc6e58f003a` · **Bytes:** 108

### `tools/awescript/src/lib.rs`
- **HY:** Rust source մոդուլ՝ lib անունով․ կոնկրետ API-ներն ու side effects-ը պետք է բացատրվեն տողային ուղեցույցում։
- **EN:** Rust source module named lib; exact APIs and side effects must be covered by the line guide.
- **Blob:** `dadcb517c1efa0d00280339d0285630d9a46e865` · **Bytes:** 2900

### `x86_64-aweos.json`
- **HY:** Կարգավորման ֆայլ՝ build/runtime/tooling վարքը սահմանելու համար։
- **EN:** Configuration file defining build, runtime, or tooling behavior.
- **Blob:** `ed4d4bf677fcca777d9781ffa7158549809b6ee8` · **Bytes:** 459

## Line-level documentation policy / Տողային փաստաթղթավորման կանոն

Detailed line-by-line explanations are to be added as companion documents after reading the current source. Each entry must cite physical line ranges and explain purpose, inputs, outputs, dependencies, state changes, and security-sensitive behavior in Armenian and English. Do not mechanically insert comments into lockfiles, generated/vendor code, minified files, binary artifacts, or data catalogs.

Տող առ տող բացատրությունները պետք է ավելացվեն ուղեկից փաստաթղթերով՝ սկզբնական կոդը կարդալուց հետո։ Յուրաքանչյուր գրառում պետք է նշի ֆիզիկական տողերի միջակայքը և հայերեն ու անգլերեն բացատրի նպատակը, մուտքերը, ելքերը, կախվածությունները, վիճակի փոփոխությունները և անվտանգության տեսանկյունից կարևոր վարքը։ Lock, generated/vendor, minified, binary և data ֆայլերի մեջ մեխանիկորեն մեկնաբանություններ մի ավելացրեք։