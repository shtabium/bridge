use bridge_core::*;
use ts_rs::TS;
fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/bridge-contracts/src");
    let mut output =
        String::from("// Generated from bridge-core Rust domain types. Do not edit.\n");
    macro_rules! emit { ($($ty:ty),* $(,)?) => { $( output.push_str("export "); output.push_str(&<$ty>::decl()); output.push('\n'); )* }; }
    emit!(
        InstallationId,
        HostId,
        ThreadId,
        SessionId,
        TurnId,
        ItemId,
        RequestId,
        AttemptId,
        UpstreamRequestId,
        PolicyId,
        ChargeId,
        CheckoutId,
        OperationId,
        SummaryId,
        CredentialRef,
        Context,
        ModelId,
        ModelRef,
        ProviderProtocol,
        ProviderAuthStyle,
        ModelLifecycle,
        ProviderCapabilities,
        ByokRequestOptions,
        ByokModel,
        ByokModelTest,
        ByokTestSummary,
        ByokConnectionTest,
        ByokTransport,
        ByokProvider,
        CredentialStatus,
        ByokBudget,
        ByokProfile,
        ByokProviderCreate,
        ReasoningEffort,
        ReasoningConfig,
        ModelParameter,
        ModelLimits,
        Route,
        Channel,
        Fallback,
        Money,
        Rounding,
        ByokPricePolicy,
        ByokPriceVariant,
        ByokCostDetails,
        Rates,
        ChannelPolicy,
        Destination,
        ForkCleanup,
        ContextPreparation,
        CheckoutMethod,
        Command,
        MutationEnvelope,
        ErrorCode,
        SafeError,
        Recovery,
        OperationState,
        Capabilities,
        Boundary,
        Authority,
        CostState,
        Usage,
        AccountState,
        ConnectionProfile,
        PaymentState,
        Balance,
        CatalogEntry,
        hosted::HostedPrice,
        hosted::HostedSelection,
        hosted::HostedPriceMultiplier,
        hosted::HostedParameter,
        hosted::HostedAdapter,
        hosted::HostedModel,
        hosted::HostedRoute,
        hosted::HostedCatalog,
        hosted::HostedNotice,
        hosted::HostedNews,
        hosted::HostedFeed,
        hosted::HostedReferral,
        referrals::ReferralCopy,
        referrals::ReferralAction,
        referrals::ReferralResult,
        referrals::ReferralOverview,
        referrals::ReferralSchedule,
        referrals::ReferralWithdrawalPolicy,
        referrals::ReferralLimits,
        referrals::ReferralTransfer,
        referrals::ReferralWithdrawal,
        referrals::ReferralReservation,
        referrals::ReferralPayout,
        referrals::ReferralInvitee,
        feed::FeedAction,
        feed::FeedResult,
        feed::FeedSummary,
        feed::FeedReadState,
        feed::FeedNotice,
        feed::FeedCredit,
        feed::FeedTarget,
        feed::FeedNews,
        support::SupportRequest,
        support_files::FileAction,
        support_files::FileResult,
        support_files::FileLimits,
        support_files::UploadView,
        support::SupportAction,
        support::SupportReply,
        support::SupportResult,
        support::CheckoutJournalView,
        support::RecoverableTopup,
        support::TopupHistoryPayment,
        support::TopupAmountOption,
        support::RubTopupAmountOption,
        support::TopupCreditHistoryItem,
        support::SupportTicket,
        support::SupportMessage,
        support::SupportAttachment,
        VisibleConversation,
        UsageMetrics,
        UiLanguage,
        AppUpdate,
        Snapshot,
        Preview,
        OperationResult,
        BridgeEvent,
        summary::SummaryContentAction,
        summary::SummaryContentRequest,
        summary::SummaryContentReply
    );
    let fixture = MutationEnvelope {
        api_version: 1,
        operation_id: OperationId("fixture-read".into()),
        context: Context {
            installation_id: InstallationId("fixture-install".into()),
            host_id: HostId("fixture-host".into()),
            thread_id: Some(ThreadId("fixture-thread".into())),
            session_id: None,
            process_generation: 1,
            target_id: None,
            renderer_generation: None,
        },
        expected_visible_thread: Some(ThreadId("fixture-thread".into())),
        expected_visible_composer: None,
        expected_revision: 0,
        command: Command::RouteGet,
    };
    std::fs::write(
        root.join("request-fixture.json"),
        serde_json::to_string_pretty(&fixture).unwrap() + "\n",
    )
    .unwrap();
    // Pretty formatting is part of generation, so drift checks are byte deterministic.
    let temporary = root.join("generated.ts");
    std::fs::write(&temporary, output).unwrap();
    let schema = serde_json::json!({"envelope": schemars::schema_for!(MutationEnvelope), "result": schemars::schema_for!(OperationResult), "snapshot": schemars::schema_for!(Snapshot), "event": schemars::schema_for!(BridgeEvent), "summary_request": schemars::schema_for!(summary::SummaryContentRequest), "summary_reply": schemars::schema_for!(summary::SummaryContentReply), "support_request": schemars::schema_for!(support::SupportRequest), "support_reply": schemars::schema_for!(support::SupportReply)});
    let byok_schema_path = root.join("byok-config.schema.json");
    let mut byok_schema: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&byok_schema_path).unwrap()).unwrap();
    for name in [
        "Money",
        "Rounding",
        "ByokPricePolicy",
        "ByokPriceVariant",
        "ByokRequestOptions",
        "ModelLimits",
        "ModelParameter",
        "ReasoningConfig",
        "ReasoningEffort",
    ] {
        if let Some(definition) = schema["snapshot"]["$defs"].get(name) {
            byok_schema["$defs"][name] = definition.clone();
        }
    }
    std::fs::write(
        &byok_schema_path,
        serde_json::to_string_pretty(&byok_schema).unwrap() + "\n",
    )
    .unwrap();
    std::fs::write(
        root.join("schema.json"),
        serde_json::to_string_pretty(&schema).unwrap() + "\n",
    )
    .unwrap();
    let status = std::process::Command::new("npx")
        .args(["--no-install", "prettier", "--write"])
        .arg(temporary)
        .arg(root.join("schema.json"))
        .arg(root.join("byok-config.schema.json"))
        .arg(root.join("request-fixture.json"))
        .status()
        .expect("npm ci is required before generation");
    assert!(status.success(), "prettier failed");
}
