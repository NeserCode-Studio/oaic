use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    domain::{
        model::{Availability, Track},
        MusicSource,
    },
    providers::{CatalogService, ProviderCapability},
    security::session::{AccountSessionStore, LocalSessionState},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountAccessState {
    LoggedOut,
    Stored,
    Expired,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackRestriction {
    None,
    LoginRequired,
    SessionExpired,
    VipRequired,
    RegionBlocked,
    CopyrightBlocked,
    Unavailable,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackAccess {
    pub source: MusicSource,
    pub account_state: AccountAccessState,
    pub restriction: TrackRestriction,
    pub can_attempt: bool,
}

pub struct TrackAccessService {
    catalog: Arc<CatalogService>,
    session_store: Option<AccountSessionStore>,
}

impl TrackAccessService {
    pub fn new(catalog: Arc<CatalogService>, session_store: Option<AccountSessionStore>) -> Self {
        Self {
            catalog,
            session_store,
        }
    }

    pub fn check(&self, track: &Track) -> TrackAccess {
        let supported = self
            .catalog
            .provider(track.id.source)
            .is_ok_and(|provider| {
                provider
                    .capabilities()
                    .supports(ProviderCapability::MediaResolution)
            });
        let account_state = self.account_state(track.id.source);
        evaluate(
            track.id.source,
            track.availability,
            account_state,
            supported,
        )
    }

    #[cfg(windows)]
    fn account_state(&self, source: MusicSource) -> AccountAccessState {
        self.session_store
            .as_ref()
            .and_then(|store| store.status(source.as_str(), now_ms()).ok())
            .map(|status| match status.state {
                LocalSessionState::NotStored => AccountAccessState::LoggedOut,
                LocalSessionState::Stored => AccountAccessState::Stored,
                LocalSessionState::Expired => AccountAccessState::Expired,
            })
            .unwrap_or(AccountAccessState::Unknown)
    }

    #[cfg(not(windows))]
    fn account_state(&self, _source: MusicSource) -> AccountAccessState {
        AccountAccessState::Unknown
    }
}

fn evaluate(
    source: MusicSource,
    availability: Availability,
    account_state: AccountAccessState,
    supported: bool,
) -> TrackAccess {
    let restriction = if !supported {
        TrackRestriction::Unsupported
    } else {
        match availability {
            Availability::RegionBlocked => TrackRestriction::RegionBlocked,
            Availability::CopyrightBlocked => TrackRestriction::CopyrightBlocked,
            Availability::Unavailable => TrackRestriction::Unavailable,
            Availability::VipOnly => match account_state {
                AccountAccessState::LoggedOut => TrackRestriction::LoginRequired,
                AccountAccessState::Expired => TrackRestriction::SessionExpired,
                AccountAccessState::Stored | AccountAccessState::Unknown => {
                    TrackRestriction::VipRequired
                }
            },
            Availability::Unknown | Availability::Available => TrackRestriction::None,
        }
    };
    let can_attempt = matches!(
        restriction,
        TrackRestriction::None | TrackRestriction::VipRequired
    );
    TrackAccess {
        source,
        account_state,
        restriction,
        can_attempt,
    }
}

#[cfg(windows)]
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_tracks_remain_available_when_an_account_expires() {
        for account in [
            AccountAccessState::LoggedOut,
            AccountAccessState::Stored,
            AccountAccessState::Expired,
            AccountAccessState::Unknown,
        ] {
            let access = evaluate(MusicSource::Netease, Availability::Available, account, true);
            assert_eq!(access.restriction, TrackRestriction::None);
            assert!(access.can_attempt);
        }
    }

    #[test]
    fn vip_tracks_require_a_session_but_do_not_assume_membership() {
        let logged_out = evaluate(
            MusicSource::Netease,
            Availability::VipOnly,
            AccountAccessState::LoggedOut,
            true,
        );
        assert_eq!(logged_out.restriction, TrackRestriction::LoginRequired);
        assert!(!logged_out.can_attempt);

        let expired = evaluate(
            MusicSource::Qq,
            Availability::VipOnly,
            AccountAccessState::Expired,
            true,
        );
        assert_eq!(expired.restriction, TrackRestriction::SessionExpired);
        assert!(!expired.can_attempt);

        for account in [AccountAccessState::Stored, AccountAccessState::Unknown] {
            let access = evaluate(MusicSource::Qq, Availability::VipOnly, account, true);
            assert_eq!(access.restriction, TrackRestriction::VipRequired);
            assert!(access.can_attempt);
        }
    }

    #[test]
    fn source_restrictions_are_explicit_and_not_retryable_as_public_content() {
        for (availability, restriction) in [
            (Availability::RegionBlocked, TrackRestriction::RegionBlocked),
            (
                Availability::CopyrightBlocked,
                TrackRestriction::CopyrightBlocked,
            ),
            (Availability::Unavailable, TrackRestriction::Unavailable),
        ] {
            let access = evaluate(
                MusicSource::Netease,
                availability,
                AccountAccessState::Stored,
                true,
            );
            assert_eq!(access.restriction, restriction);
            assert!(!access.can_attempt);
        }
        let unsupported = evaluate(
            MusicSource::Qq,
            Availability::Available,
            AccountAccessState::Stored,
            false,
        );
        assert_eq!(unsupported.restriction, TrackRestriction::Unsupported);
        assert!(!unsupported.can_attempt);
    }

    #[test]
    fn access_contract_is_source_scoped_and_serializable() {
        let value = serde_json::to_value(evaluate(
            MusicSource::Qq,
            Availability::VipOnly,
            AccountAccessState::Stored,
            true,
        ))
        .expect("serialize access");
        assert_eq!(value["source"], "qq");
        assert_eq!(value["accountState"], "stored");
        assert_eq!(value["restriction"], "vip_required");
        assert_eq!(value["canAttempt"], true);
    }
}
