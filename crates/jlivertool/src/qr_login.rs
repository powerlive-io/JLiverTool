use super::EventSender;
use jlivertool_core::bilibili::api::{BiliApi, NavData, QrCodeStatus, UserInfoData};
use jlivertool_core::events::Event;
use jlivertool_core::types::Cookies;
use std::time::Duration;
use tokio::task::JoinHandle;
use tracing::{error, warn};

pub(super) struct Account {
    cookies: Cookies,
    user_info: UserInfoData,
}

impl Account {
    pub fn verified(cookies: Cookies, nav: NavData) -> Option<Self> {
        let mid = nav.mid?;
        if !nav.is_login || mid == 0 || !cookies.is_valid() || cookies.user_id() != Some(mid) {
            return None;
        }
        let user_info = UserInfoData {
            mid,
            name: nav.uname.unwrap_or_default(),
            face: nav.face.unwrap_or_default(),
            sign: String::new(),
            level: 0,
            sex: String::new(),
            birthday: String::new(),
            top_photo: String::new(),
            fans_badge: false,
            official: Default::default(),
            vip: Default::default(),
            live_room: None,
        };
        Some(Self { cookies, user_info })
    }

    pub fn into_parts(self) -> (Cookies, UserInfoData) {
        (self.cookies, self.user_info)
    }
}

enum Outcome {
    Verified(Account),
    Retry(Cookies),
    Failed(QrCodeStatus),
}

impl Outcome {
    fn from_nav(cookies: Cookies, result: anyhow::Result<NavData>) -> Self {
        match result {
            Ok(nav) => Account::verified(cookies, nav)
                .map(Self::Verified)
                .unwrap_or(Self::Failed(QrCodeStatus::Rejected)),
            Err(e) => {
                warn!("Failed to verify QR login: {e}");
                Self::Retry(cookies)
            }
        }
    }

    fn status(&self) -> QrCodeStatus {
        match self {
            Self::Verified(_) => QrCodeStatus::Success,
            Self::Retry(_) => QrCodeStatus::VerificationUnavailable,
            Self::Failed(status) => *status,
        }
    }
}

#[derive(Default)]
pub(super) struct QrLogin {
    pending: Option<(u64, JoinHandle<Outcome>)>,
}

impl QrLogin {
    pub fn start(
        &mut self,
        request_id: u64,
        api: BiliApi,
        events: EventSender,
        retry: Option<Cookies>,
    ) {
        self.abort();
        let task = tokio::spawn(async move {
            let scan = match retry {
                Some(cookies) => Ok(cookies),
                None => poll(request_id, &api, &events).await,
            };
            let outcome = match scan {
                Ok(mut cookies) => {
                    cookies.ensure_buvid3();
                    let _ = events.send(Event::QrLoginStatus {
                        request_id,
                        status: QrCodeStatus::Verifying,
                    });
                    let result = api.with_cookies(cookies.clone()).nav().await;
                    Outcome::from_nav(cookies, result)
                }
                Err(status) => Outcome::Failed(status),
            };
            let _ = events.send(Event::QrLoginStatus {
                request_id,
                status: outcome.status(),
            });
            outcome
        });
        self.pending = Some((request_id, task));
    }

    pub fn abort(&mut self) {
        if let Some((_, task)) = self.pending.take() {
            task.abort();
        }
    }

    pub fn cancel(&mut self, request_id: u64) {
        if matches!(self.pending, Some((id, _)) if id == request_id) {
            self.abort();
        }
    }

    // The UI acknowledges Success only if it hasn't already cancelled or started
    // another login. Until then even a completed task owns its cookies privately.
    async fn take(&mut self, request_id: u64) -> Option<Outcome> {
        let (_, task) = self.pending.take_if(|(id, _)| *id == request_id)?;
        task.await.ok()
    }

    pub async fn confirm(&mut self, request_id: u64) -> Option<Account> {
        match self.take(request_id).await? {
            Outcome::Verified(account) => Some(account),
            _ => None,
        }
    }

    pub async fn take_retry(&mut self, request_id: u64) -> Option<Cookies> {
        match self.take(request_id).await? {
            Outcome::Retry(cookies) => Some(cookies),
            _ => None,
        }
    }
}

async fn poll(
    request_id: u64,
    api: &BiliApi,
    events: &EventSender,
) -> Result<Cookies, QrCodeStatus> {
    let qr = api.qr_generate().await.map_err(|e| {
        error!("Failed to generate QR code: {}", e);
        QrCodeStatus::Error
    })?;
    let _ = events.send(Event::QrCodeGenerated {
        request_id,
        url: qr.url,
    });

    const INTERVAL: Duration = Duration::from_secs(2);
    for _ in 0..60 {
        tokio::time::sleep(INTERVAL).await;
        let (status, cookies) = match api.qr_poll(&qr.qrcode_key).await {
            Ok(result) => result,
            Err(e) => {
                error!("Failed to poll QR status: {}", e);
                tokio::time::sleep(INTERVAL).await;
                continue;
            }
        };
        match status {
            QrCodeStatus::NeedScan | QrCodeStatus::NeedConfirm => {
                let _ = events.send(Event::QrLoginStatus { request_id, status });
            }
            QrCodeStatus::Success => return cookies.ok_or(QrCodeStatus::Error),
            _ => return Err(status),
        }
    }
    Err(QrCodeStatus::Expired)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookies(uid: &str) -> Cookies {
        Cookies {
            dede_user_id: uid.into(),
            sessdata: "scan".into(),
            bili_jct: "csrf".into(),
            ..Default::default()
        }
    }

    fn nav(mid: Option<u64>) -> NavData {
        NavData {
            is_login: true,
            mid,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn only_a_matching_nonzero_identity_can_be_confirmed() {
        let mut logged_out = nav(Some(5));
        logged_out.is_login = false;
        let mut incomplete = cookies("5");
        incomplete.sessdata.clear();
        for (candidate, response) in [
            (cookies("5"), logged_out),
            (cookies("0"), nav(Some(0))),
            (cookies("5"), nav(None)),
            (cookies("5"), nav(Some(6))),
            (cookies("invalid"), nav(Some(5))),
            (incomplete, nav(Some(5))),
        ] {
            let outcome = Outcome::from_nav(candidate, Ok(response));
            assert_eq!(outcome.status(), QrCodeStatus::Rejected);
            let mut login = QrLogin {
                pending: Some((1, tokio::spawn(async move { outcome }))),
            };
            assert!(login.confirm(1).await.is_none());
        }
    }

    #[tokio::test]
    async fn failed_verification_is_private_and_retriable_once_until_cancelled() {
        let offline = || {
            let outcome = Outcome::from_nav(cookies("5"), Err(anyhow::anyhow!("offline")));
            assert_eq!(outcome.status(), QrCodeStatus::VerificationUnavailable);
            tokio::spawn(async move { outcome })
        };
        let mut login = QrLogin {
            pending: Some((1, offline())),
        };
        assert!(login.confirm(1).await.is_none());
        login.pending = Some((2, offline()));
        login.cancel(2);
        assert!(login.take_retry(2).await.is_none());
        login.pending = Some((3, offline()));
        assert!(login.take_retry(2).await.is_none());
        let candidate = login.take_retry(3).await.unwrap();
        assert!(login.take_retry(3).await.is_none());
        login.pending = Some((
            4,
            tokio::spawn(async move { Outcome::from_nav(candidate, Ok(nav(Some(5)))) }),
        ));
        login.cancel(3);
        assert!(login.confirm(3).await.is_none());
        let (cookies, user) = login.confirm(4).await.unwrap().into_parts();
        assert_eq!(cookies.sessdata, "scan");
        assert_eq!(user.mid, 5);
    }

    #[tokio::test]
    async fn cancel_stops_the_matching_task_only() {
        let (mut tx, rx) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let _ = rx.await;
            Outcome::Failed(QrCodeStatus::Error)
        });
        let mut login = QrLogin {
            pending: Some((2, task)),
        };
        login.cancel(1);
        assert!(login.confirm(1).await.is_none());
        assert!(!tx.is_closed());
        login.cancel(2);
        tokio::time::timeout(Duration::from_secs(1), tx.closed())
            .await
            .expect("cancellation must drop the polling future");
        assert!(login.confirm(2).await.is_none());
    }

    #[tokio::test]
    async fn completed_credentials_are_discarded_on_cancel_and_can_only_be_accepted_once() {
        let success = || tokio::spawn(async { Outcome::from_nav(cookies("5"), Ok(nav(Some(5)))) });
        let task = success();
        while !task.is_finished() {
            tokio::task::yield_now().await;
        }
        let mut login = QrLogin {
            pending: Some((1, task)),
        };
        login.cancel(1);
        assert!(login.confirm(1).await.is_none());

        login.pending = Some((2, success()));
        assert!(login.confirm(1).await.is_none());
        assert!(login.confirm(2).await.is_some());
        assert!(login.confirm(2).await.is_none());
    }
}
