import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  LoaderCircle,
  LogIn,
  LogOut,
  MessageSquareText,
  QrCode,
  RefreshCw,
  Send,
} from "lucide-react";

import { SettingItemShell } from "@/components/SettingItems";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useI18n, useToast } from "@/composables";
import { MUSIC_UI_EVENTS } from "@/shared/music";

type QrPhase =
  | "idle"
  | "creating"
  | "waiting"
  | "scanned"
  | "verifying"
  | "succeeded"
  | "expired"
  | "cancelled"
  | "failed";

interface QrStatus {
  phase: QrPhase;
  code: number | null;
  detail: string | null;
}

interface LocalSessionStatus {
  state: "not_stored" | "stored" | "expired";
}

interface SmsActionResult {
  code: number;
  persisted: boolean;
  detail: string | null;
}

interface SmsFeedback {
  action: "send" | "login";
  code: number;
  success: boolean;
}

const INITIAL_QR_STATUS: QrStatus = {
  phase: "idle",
  code: null,
  detail: null,
};

function notifyAccountChanged() {
  window.dispatchEvent(new Event(MUSIC_UI_EVENTS.accountChanged));
}

function qrIsActive(phase: QrPhase) {
  return ["creating", "waiting", "scanned", "verifying"].includes(phase);
}

export default function NeteaseLoginSetting() {
  const { t } = useI18n();
  const toast = useToast({ duration: 2500 });
  const [dialogOpen, setDialogOpen] = useState(false);
  const [activeTab, setActiveTab] = useState("qr");
  const [sessionState, setSessionState] =
    useState<LocalSessionStatus["state"]>("not_stored");
  const [logoutOpen, setLogoutOpen] = useState(false);
  const [logoutBusy, setLogoutBusy] = useState(false);
  const [qrStatus, setQrStatus] = useState<QrStatus>(INITIAL_QR_STATUS);
  const [qrSvg, setQrSvg] = useState<string | null>(null);
  const [qrBusy, setQrBusy] = useState(false);
  const [phone, setPhone] = useState("");
  const [countryCode, setCountryCode] = useState("86");
  const [captcha, setCaptcha] = useState("");
  const [smsBusy, setSmsBusy] = useState<"send" | "login" | null>(null);
  const [smsFeedback, setSmsFeedback] = useState<SmsFeedback | null>(null);
  const [cooldown, setCooldown] = useState(0);
  const startedRef = useRef(false);
  const qrRequestRef = useRef(0);
  const cancelPromiseRef = useRef<Promise<void> | null>(null);
  const qrActive = qrIsActive(qrStatus.phase);

  const refreshAccount = useCallback(async () => {
    try {
      const status = await invoke<LocalSessionStatus>("netease_account_status");
      setSessionState(status.state);
    } catch {
      // Keep the last known local account state when the backend is unavailable.
    }
  }, []);

  const cancelQr = useCallback(async () => {
    const operation = invoke("cancel_netease_qr_login").then(() => undefined);
    cancelPromiseRef.current = operation;
    try {
      await operation;
    } finally {
      if (cancelPromiseRef.current === operation)
        cancelPromiseRef.current = null;
    }
  }, []);

  useEffect(() => {
    void refreshAccount();
  }, [refreshAccount]);

  useEffect(() => {
    if (!dialogOpen || !qrActive) return;
    const timer = window.setInterval(() => {
      const requestId = qrRequestRef.current;
      void invoke<QrStatus>("netease_qr_login_status")
        .then((status) => {
          if (requestId === qrRequestRef.current) setQrStatus(status);
        })
        .catch(() => undefined);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [dialogOpen, qrActive, qrStatus.phase]);

  useEffect(() => {
    if (qrStatus.phase === "succeeded") {
      void refreshAccount().then(notifyAccountChanged);
    }
  }, [qrStatus.phase, refreshAccount]);

  useEffect(() => {
    if (cooldown <= 0) return;
    const timer = window.setInterval(
      () => setCooldown((value) => Math.max(0, value - 1)),
      1000
    );
    return () => window.clearInterval(timer);
  }, [cooldown]);

  useEffect(
    () => () => {
      if (startedRef.current) void cancelQr().catch(() => undefined);
    },
    [cancelQr]
  );

  const changeDialogOpen = (open: boolean) => {
    if (open) {
      openDialog();
      return;
    }
    qrRequestRef.current += 1;
    setDialogOpen(false);
    setCaptcha("");
    setQrBusy(false);
    setQrSvg(null);
    setQrStatus(INITIAL_QR_STATUS);
    if (startedRef.current) void cancelQr().catch(() => undefined);
  };

  const openDialog = () => {
    setDialogOpen(true);
    setActiveTab("qr");
    void startQr();
  };

  const changeTab = (value: string) => {
    setActiveTab(value);
    if (value === "qr" && !qrSvg && !qrActive) void startQr();
  };

  const startQr = async () => {
    if (qrBusy) return;
    const requestId = ++qrRequestRef.current;
    startedRef.current = true;
    setQrBusy(true);
    setQrStatus({ phase: "creating", code: null, detail: null });
    const pendingCancel = cancelPromiseRef.current;
    if (pendingCancel) await pendingCancel.catch(() => undefined);
    if (requestId !== qrRequestRef.current) return;
    try {
      const challenge = await invoke<{ svg: string }>("start_netease_qr_login");
      if (requestId !== qrRequestRef.current) return;
      setQrSvg(challenge.svg);
      setQrStatus({ phase: "waiting", code: 801, detail: null });
    } catch {
      if (requestId !== qrRequestRef.current) return;
      setQrStatus({ phase: "failed", code: null, detail: "request_failed" });
      toast.error("Settings.items.netease-login.error");
    } finally {
      if (requestId === qrRequestRef.current) setQrBusy(false);
    }
  };

  const sendSms = async () => {
    if (smsBusy || cooldown > 0) return;
    setSmsBusy("send");
    setSmsFeedback(null);
    try {
      const result = await invoke<SmsActionResult>("send_netease_sms_code", {
        phone,
        countryCode,
      });
      const success = result.code === 200;
      setSmsFeedback({ action: "send", code: result.code, success });
      if (success) setCooldown(60);
    } catch {
      toast.error("Settings.items.netease-login.error");
    } finally {
      setSmsBusy(null);
    }
  };

  const logout = async () => {
    if (logoutBusy) return;
    setLogoutBusy(true);
    try {
      const status = await invoke<LocalSessionStatus>("logout_netease_account");
      setSessionState(status.state);
      setLogoutOpen(false);
      notifyAccountChanged();
      toast.success("Settings.items.netease-login.logout.succeeded");
    } catch {
      toast.error("Settings.items.netease-login.error");
    } finally {
      setLogoutBusy(false);
    }
  };

  const loginSms = async (event: React.FormEvent) => {
    event.preventDefault();
    if (smsBusy) return;
    setSmsBusy("login");
    setSmsFeedback(null);
    const submittedCaptcha = captcha;
    try {
      const result = await invoke<SmsActionResult>("login_netease_with_sms", {
        phone,
        countryCode,
        captcha: submittedCaptcha,
      });
      const success = result.code === 200 && result.persisted;
      setSmsFeedback({ action: "login", code: result.code, success });
      if (success) {
        await refreshAccount();
        notifyAccountChanged();
      }
    } catch {
      toast.error("Settings.items.netease-login.error");
    } finally {
      setCaptcha("");
      setSmsBusy(null);
    }
  };

  const accountBadge =
    sessionState === "stored"
      ? "default"
      : sessionState === "expired"
        ? "destructive"
        : "outline";
  const qrBadge =
    qrStatus.phase === "succeeded"
      ? "default"
      : qrStatus.phase === "failed" || qrStatus.phase === "expired"
        ? "destructive"
        : "outline";
  const qrStatusText =
    qrStatus.detail === "behavior_verification_required"
      ? t("Settings.items.netease-login.qr.status.verification_required")
      : t(`Settings.items.netease-login.qr.status.${qrStatus.phase}`);
  const smsFeedbackText = smsFeedback
    ? smsFeedback.success
      ? t(
          smsFeedback.action === "send"
            ? "Settings.items.netease-login.sms.sent"
            : "Settings.items.netease-login.sms.succeeded"
        )
      : `${t("Settings.items.netease-login.sms.failed")} (${smsFeedback.code})`
    : null;

  return (
    <>
      <SettingItemShell title={t("Settings.items.netease-login.title")}>
        <Badge variant={accountBadge}>
          {t(`Settings.items.netease-login.account.${sessionState}`)}
        </Badge>
        {sessionState !== "not_stored" ? (
          <AlertDialog open={logoutOpen} onOpenChange={setLogoutOpen}>
            <AlertDialogTrigger asChild>
              <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={logoutBusy}
              >
                <LogOut />
                {t("Settings.items.netease-login.logout.action")}
              </Button>
            </AlertDialogTrigger>
            <AlertDialogContent>
              <AlertDialogHeader>
                <AlertDialogTitle>
                  {t("Settings.items.netease-login.logout.title")}
                </AlertDialogTitle>
                <AlertDialogDescription>
                  {t("Settings.items.netease-login.logout.description")}
                </AlertDialogDescription>
              </AlertDialogHeader>
              <AlertDialogFooter>
                <AlertDialogCancel disabled={logoutBusy}>
                  {t("Settings.items.netease-login.logout.cancel")}
                </AlertDialogCancel>
                <AlertDialogAction
                  className="bg-destructive hover:bg-destructive/90 text-destructive-foreground"
                  disabled={logoutBusy}
                  onClick={(event) => {
                    event.preventDefault();
                    void logout();
                  }}
                >
                  {logoutBusy ? (
                    <LoaderCircle className="animate-spin" />
                  ) : (
                    <LogOut />
                  )}
                  {t("Settings.items.netease-login.logout.confirm")}
                </AlertDialogAction>
              </AlertDialogFooter>
            </AlertDialogContent>
          </AlertDialog>
        ) : null}
        <Button
          type="button"
          size="sm"
          disabled={logoutBusy}
          onClick={openDialog}
        >
          <LogIn />
          {t("Settings.items.netease-login.action")}
        </Button>
      </SettingItemShell>

      <Dialog open={dialogOpen} onOpenChange={changeDialogOpen}>
        <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-md">
          <DialogHeader>
            <DialogTitle>
              {t("Settings.items.netease-login.dialog.title")}
            </DialogTitle>
            <DialogDescription className="sr-only">
              {t("Settings.items.netease-login.dialog.description")}
            </DialogDescription>
          </DialogHeader>

          <Tabs value={activeTab} onValueChange={changeTab} className="w-full">
            <TabsList className="grid w-full grid-cols-2">
              <TabsTrigger value="qr" className="gap-2">
                <QrCode />
                {t("Settings.items.netease-login.tabs.qr")}
              </TabsTrigger>
              <TabsTrigger value="sms" className="gap-2">
                <MessageSquareText />
                {t("Settings.items.netease-login.tabs.sms")}
              </TabsTrigger>
            </TabsList>

            <TabsContent value="qr">
              <div className="flex min-h-80 flex-col items-center justify-center gap-4 py-3">
                {/* SVG is generated locally by the Rust qrcode crate. */}
                <button
                  type="button"
                  className="group focus-visible:ring-ring relative flex aspect-square w-64 max-w-full items-center justify-center overflow-hidden rounded-md bg-white focus-visible:ring-2 focus-visible:ring-offset-2 focus-visible:outline-none disabled:cursor-not-allowed"
                  disabled={qrBusy || qrStatus.phase === "verifying"}
                  onClick={() => void startQr()}
                  aria-label={t("Settings.items.netease-login.qr.refresh")}
                  title={t("Settings.items.netease-login.qr.refresh")}
                >
                  {qrSvg ? (
                    <div
                      className="size-full p-3 [&_svg]:block [&_svg]:size-full"
                      dangerouslySetInnerHTML={{ __html: qrSvg }}
                    />
                  ) : qrBusy ? (
                    <LoaderCircle className="text-muted-foreground size-9 animate-spin" />
                  ) : (
                    <QrCode className="text-muted-foreground size-9" />
                  )}
                  {qrSvg && !qrBusy && qrStatus.phase !== "verifying" ? (
                    <span className="absolute inset-0 flex items-center justify-center bg-white/45 opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100">
                      <span className="rounded-full bg-neutral-900/80 p-3 text-white">
                        <RefreshCw className="size-6" />
                      </span>
                    </span>
                  ) : null}
                  {qrBusy && qrSvg ? (
                    <span className="absolute inset-0 flex items-center justify-center bg-white/60 backdrop-blur-sm">
                      <LoaderCircle className="size-8 animate-spin text-neutral-700" />
                    </span>
                  ) : null}
                </button>
                <Badge variant={qrBadge}>
                  {qrStatus.code &&
                  (qrStatus.phase === "failed" || qrStatus.phase === "expired")
                    ? `${qrStatusText} (${qrStatus.code})`
                    : qrStatusText}
                </Badge>
              </div>
            </TabsContent>

            <TabsContent value="sms">
              <form
                className="stack-5 py-3"
                onSubmit={(event) => void loginSms(event)}
              >
                <div className="grid grid-cols-[6rem_minmax(0,1fr)] gap-3">
                  <div className="stack-2">
                    <Label htmlFor="netease-country-code">
                      {t("Settings.items.netease-login.sms.country")}
                    </Label>
                    <Input
                      id="netease-country-code"
                      value={countryCode}
                      onChange={(event) => setCountryCode(event.target.value)}
                      inputMode="numeric"
                      maxLength={4}
                      required
                    />
                  </div>
                  <div className="stack-2">
                    <Label htmlFor="netease-phone">
                      {t("Settings.items.netease-login.sms.phone")}
                    </Label>
                    <Input
                      id="netease-phone"
                      value={phone}
                      onChange={(event) => setPhone(event.target.value)}
                      type="tel"
                      inputMode="numeric"
                      autoComplete="tel"
                      maxLength={15}
                      required
                    />
                  </div>
                </div>
                <div className="stack-2">
                  <Label htmlFor="netease-captcha">
                    {t("Settings.items.netease-login.sms.captcha")}
                  </Label>
                  <div className="flex gap-2">
                    <Input
                      id="netease-captcha"
                      value={captcha}
                      onChange={(event) => setCaptcha(event.target.value)}
                      inputMode="numeric"
                      autoComplete="one-time-code"
                      maxLength={8}
                      required
                    />
                    <Button
                      type="button"
                      variant="outline"
                      className="min-w-28"
                      disabled={smsBusy !== null || cooldown > 0 || !phone}
                      onClick={() => void sendSms()}
                    >
                      {smsBusy === "send" ? (
                        <LoaderCircle className="animate-spin" />
                      ) : (
                        <Send />
                      )}
                      {cooldown > 0
                        ? `${cooldown}s`
                        : t("Settings.items.netease-login.sms.send")}
                    </Button>
                  </div>
                </div>
                {smsFeedbackText ? (
                  <p
                    className={
                      smsFeedback?.success
                        ? "text-muted-foreground text-sm"
                        : "text-destructive text-sm"
                    }
                  >
                    {smsFeedbackText}
                  </p>
                ) : null}
                <Button
                  type="submit"
                  disabled={smsBusy !== null || !phone || !captcha}
                >
                  {smsBusy === "login" ? (
                    <LoaderCircle className="animate-spin" />
                  ) : (
                    <LogIn />
                  )}
                  {t("Settings.items.netease-login.sms.login")}
                </Button>
              </form>
            </TabsContent>
          </Tabs>
        </DialogContent>
      </Dialog>
    </>
  );
}
