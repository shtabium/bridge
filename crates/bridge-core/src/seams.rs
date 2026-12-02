//! Narrow adapter contracts. Implementations must enforce authority again at their boundary.
use crate::*;
pub trait Clock {
    fn now_unix_ms(&self) -> u64;
}
pub trait FailureInjector {
    fn fail_at(&self, checkpoint: &str) -> bool;
}
pub trait DesktopAdapter {
    fn capabilities(&self, context: &Context) -> Capabilities;
    fn discover(&self) -> Result<Vec<Context>, SafeError>;
    fn attach(&mut self, context: &Context) -> Result<(), SafeError>;
    fn context(&self) -> Result<Context, SafeError>;
    fn boundary(&self, context: &Context) -> Result<Boundary, SafeError>;
    fn rebind(
        &mut self,
        request: &MutationEnvelope,
        destination: &Destination,
    ) -> Result<(), SafeError>;
    fn fork(
        &mut self,
        request: &MutationEnvelope,
        destination: &Destination,
    ) -> Result<Context, SafeError>;
    fn prepare_summary(&self, request: &MutationEnvelope) -> Result<SummaryId, SafeError>;
    fn new_chat(
        &mut self,
        request: &MutationEnvelope,
        destination: &Destination,
    ) -> Result<Context, SafeError>;
    fn insert_draft(&mut self, context: &Context, summary: &SummaryId) -> Result<(), SafeError>;
    fn dispose(&mut self) -> Result<(), SafeError>;
}
pub trait BindingRepository {
    fn get(&self, context: &Context) -> Result<Option<Snapshot>, SafeError>;
    fn compare_and_set(
        &mut self,
        context: &Context,
        expected_revision: u32,
        snapshot: &Snapshot,
    ) -> Result<(), SafeError>;
}
/// Same ID + same envelope reconciles; same ID + different envelope is OPERATION_CONFLICT.
pub trait OperationRepository {
    fn accept(&mut self, request: &MutationEnvelope) -> Result<OperationResult, SafeError>;
    fn get(&self, id: &OperationId) -> Result<Option<OperationResult>, SafeError>;
    /// Exact persisted intent; None fails closed when an adapter cannot supply it.
    fn request(&self, _id: &OperationId) -> Result<Option<MutationEnvelope>, SafeError> {
        Ok(None)
    }
    fn store(&mut self, result: &OperationResult) -> Result<(), SafeError>;
}
pub trait OwnershipRepository {
    fn preview_restore(&self, context: &Context) -> Result<Preview, SafeError>;
    fn restore(&mut self, request: &MutationEnvelope) -> Result<(), SafeError>;
}
pub trait RequestMetadataRepository {
    fn record(
        &mut self,
        request: &RequestId,
        context: &Context,
        usage: &Usage,
    ) -> Result<(), SafeError>;
}
/// Renderer only receives references. Credential values never cross this trait's interface.
pub trait Vault {
    fn is_available(&self, reference: &CredentialRef) -> Result<bool, SafeError>;
    fn remove(&mut self, reference: &CredentialRef) -> Result<(), SafeError>;
}
/// Handle must be authenticated and issued by a verified engine adapter. Ambiguity rejects.
pub trait CorrelationResolver {
    fn resolve_authenticated_handle(
        &self,
        handle: &[u8],
    ) -> Result<(Context, RequestId, Destination), SafeError>;
}
pub trait AccountService {
    fn state(&self) -> Result<AccountState, SafeError>;
}
pub trait CatalogService {
    fn entries(&self) -> Result<Vec<CatalogEntry>, SafeError>;
}
pub trait UsageService {
    fn usage(&self, context: &Context) -> Result<Usage, SafeError>;
    fn balance(&self) -> Result<Balance, SafeError>;
}
