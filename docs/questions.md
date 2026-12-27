# Open questions

These are proposals, not owner decisions. Resolve each before the indicated behavior ships.

| When | Decision | Working suggestion |
| --- | --- | --- |
| First board | What counts as complete for a parent issue? | Explicit completion after all required children and current deliverables pass review. Allow an explained owner override |
| First schema | Keep a single implicit workspace or expose multiple workspaces? | [ADR-0008](adr/0008-workspace.md) proposes one automatic workspace. Revisit multiple only for separate ownership or access requirements |
| First worker | Does direct Bubblewrap pass live E7–E9 trials on the Ubuntu homeserver (and later NixOS)? | Owner chose to evaluate direct non-setuid `/usr/bin/bwrap` + exact-path AppArmor on Ubuntu with standalone Nix first, retaining NixOS parity later ([setup & rollback](worker-isolation-setup.md)). Keep untrusted execution disabled until live trials pass |
| First worker | Does the owner accept the host-wide risk of `flags=(unconfined)` + `userns,` on `/usr/bin/bwrap` before installing the AppArmor profile? | **Pending explicit owner risk acceptance (blocks setup; no assumed consent).** [examples/apparmor/black-shores-bwrap](../examples/apparmor/black-shores-bwrap) attaches to the general launcher `/usr/bin/bwrap` with `flags=(unconfined)`, so it is **not worker-only**: every local caller of `/usr/bin/bwrap` and inherited programs launched through it (unless the caller passes `--disable-userns` or transitions profiles) gain `userns` creation, while direct non-`bwrap` unconfined processes stay under `kernel.apparmor_restrict_unprivileged_userns=1`. Block host setup ([setup & rollback](worker-isolation-setup.md)) until the owner explicitly accepts this risk or chooses a VM backend fallback; trusted fixtures only until live trials pass |
| Remote access | How does the owner sign in and reach previews? | Private access initially, authenticated browser sessions and a separate preview origin |
| Delivery | How should the owner vary automation on a single issue? | Show the project default and allow an explicit selection among permitted workflows. See [F3](specs/delivery.md#f3--delivery-workflows) |
| First Git workflow | Which branches and PRs should the forge see? | Keep child worktrees local by default. Publish one integrated issue branch and PR when authorized. Allow separate delivery for independently reviewable subissues |
| Review storage | How long should relaunch inputs survive after review? | Retain them across iterations. Expose disk usage and expiry before cleanup |
| Preview state | Should an older revision restore its previous test data? | Start with fresh seeded fixtures and make any snapshot restoration explicit |
| Preview client | Does a full browser improve the review workflow? | Trial an isolated frame, optional element picker and separate tab before choosing |
| Preview services | Can the worker reuse devenv in the chosen sandbox? | Test [ADR-0017](adr/0017-preview-services.md) with two concurrent revisions |
| Coordinator | How should expanded scope and budget escalation be handled? | Ask on material changes, show a scope diff and disallow automatic paid fallback |
| Forge sync | Does assignment authorize work or only intake? | Import immediately and apply per-project start policy. Treat mentions as requests subject to actor checks |
| Forge sync | Should an upstream close stop an active run? | Suspend further dispatch and ask about ongoing work |
| Automations | Where should recurring work appear? | Group routine occurrences in automation history by default. Keep results in Artifacts, decisions in Inbox and let the owner pin work to the board |
| Coordinator approvals | Should coordinator approval requests also appear in the inbox? | Show them in the conversation first ([H5](specs/home.md#h5--coordinator-approvals-and-activity)). Add inbox rows grouped by thread once the inbox covers conversation threads |
| Coordinator questions | How should clarifying questions from a coordinator run be answered? | Relay them like approvals, with free text or the offered choices. Until then, a run that asks waits until the coordinator's timeout |
| Vault layout | How are vault areas mapped to access? | PC-10 uses `projects/<KEY>/` per project, `shared/` for explicitly shared references and owner-only for everything else. Agents write project notes directly and propose edits elsewhere for review; owner path rules override both |
| Vault permission | Does the project policy `vault_write` govern the knowledge vault? | Not yet. Its current label refers to a credentials vault, so PC-10 uses vault path rules instead. Rename or split the policy key before relying on it |
| Learning sources | Which owner feedback can ground a learning or skill draft? | Owner issue messages to the specialist and owner reviews with feedback. Mirrored Discord and inbox copies need one canonical feedback record before they count once |
| Leased runs | Where does a stopped run leave its issue? | PC-07 returns an In progress issue to Todo with an explicit Retry. Failures and lost leases block the issue with a reason |
| Leased runs | Should retained outputs of a lost lease be published automatically? | No. PC-07 requires an owner or coordinator to reconcile them once before any retry |
| Leased runs | Which authority allows cloud inference and paid API billing? | PC-07 requires project `new_provider: allow` for cloud-inference workers, and `api_spend: allow` plus a positive profile `costConstraints.budgetCents` for direct API billing. A private task (`costConstraints.localOnly`) never uses cloud inference. Spend is not yet metered against the budget |
| Leased runs | How does a worker on another host reach the server? | The PC-07 worker accepts only loopback HTTP and has no TLS client. Use a local tunnel, or add a TLS client once a remote worker is planned |
| Leased runs | How are task descendants contained if the worker crashes? | The fixture launcher relies on a parent-death signal and a sweep at restart. The sandbox launcher from the isolation trial should die with the worker and use a PID namespace before real adapters run |
| Leased runs | What lease, retry and quiet-run limits apply? | 30-second lease, three attempts unless `delegationLimits.maxAttempts` is set, and a run flagged quiet after five minutes without events while heartbeats continue |
| Distribution | Which license and public name are appropriate? | Keep Black Shores as the working name and defer licensing until distribution |
