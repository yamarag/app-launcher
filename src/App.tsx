import { useRef, useState } from "react";
import AppRow from "@/components/AppRow";
import ConfirmDialog from "@/components/ConfirmDialog";
import Footer from "@/components/Footer";
import { tauriBackend, type Backend } from "@/lib/backend";
import { compareVersions } from "@/lib/describe";
import { useLauncher } from "@/lib/useLauncher";
import { useOverflows } from "@/lib/useOverflows";

/** 前の版に戻すのを確かめている */
interface Asking {
  id: string;
  version: string;
  /** 確かめ始めたときに入っていた版 */
  installed: string;
  opener: HTMLElement;
}

export default function App({ backend = tauriBackend }: { backend?: Backend }) {
  const { state, picks, receivedAt, pick } = useLauncher(backend);
  const [asking, setAsking] = useState<Asking | null>(null);
  const main = useRef<HTMLElement>(null);
  const scrolls = useOverflows(main, state);
  // アプリを入れるのと、ランチャー自身の更新は、同時に1つだけ
  const busy =
    state !== null && (state.own.job !== null || state.apps.some((app) => app.job !== null));

  const askedApp = state?.apps.find((app) => app.id === asking?.id);
  const stillAsked =
    asking !== null &&
    !busy &&
    askedApp !== undefined &&
    askedApp.installed === asking.installed &&
    askedApp.situation !== "unsupported" &&
    askedApp.versions.includes(asking.version);
  // 聞いていたことが変わったら、入れずに閉じる。後で同じ状態に戻っても、出し直さない
  if (asking && !stillAsked) setAsking(null);

  /** `installed` は、頼むと決めたときに画面に出ていた版 */
  const install = (id: string, version: string, installed: string | null) => {
    // 入れている間、欄にはこの版を出し続ける。Rust が断ると選んだままになるが、
    // 欄とボタンは同じ版を指すので、押し直せるだけで困らない
    pick(id, version);
    backend.installVersion(id, version, installed).catch(console.error);
  };

  return (
    // 高さは中身で決まり、画面の8割を超えたら一覧の中だけを送る。確認が出ている間は、収まる高さにする
    <div
      // マウスで押したか。キーボードや読み上げで押したときは、`detail` が 0 になる
      onClickCapture={(event) =>
        event.currentTarget.toggleAttribute("data-mouse", event.detail > 0)
      }
      onKeyDownCapture={(event) => event.currentTarget.removeAttribute("data-mouse")}
      className={`flex max-h-[calc(var(--screen-height)*0.8)] w-[700px] flex-col ${asking ? "min-h-[260px]" : ""}`}
    >
      <main
        ref={main}
        // WebKit は、送れるだけの場所をキーボードで選ばせないので、送れるときは選べるようにする
        tabIndex={scrolls ? 0 : undefined}
        className="relative min-h-0 flex-1 overflow-y-auto focus-visible:outline-3 focus-visible:-outline-offset-3 focus-visible:outline-ink"
      >
        <h1 className="sr-only">AppLauncher</h1>
        {/* Safari の仲間は、点を消した `ul` を一覧として読まない */}
        <ul role="list" className="px-[26px]">
          {state?.apps.map((app) => (
            <AppRow
              key={app.id}
              app={app}
              checking={state.checking}
              busy={busy}
              picked={picks[app.id]}
              onPick={(version) => pick(app.id, version)}
              onInstall={(version, opener) => {
                const { id, installed } = app;
                // 「もう一度」でも戻すことがあるので、ボタンの名前ではなく版で決める
                if (installed !== null && compareVersions(version, installed) < 0) {
                  setAsking({ id, version, installed, opener });
                } else {
                  install(id, version, installed);
                }
              }}
              onOpen={() => void backend.openApp(app.id).catch(console.error)}
            />
          ))}
        </ul>
      </main>
      {state && (
        <Footer
          version={state.version}
          own={state.own}
          checkedAt={state.checkedAt}
          checking={state.checking}
          now={receivedAt}
          busy={busy}
          onUpdate={() => void backend.updateLauncher().catch(console.error)}
          onCheck={() => void backend.checkNow().catch(console.error)}
        />
      )}
      {stillAsked && (
        <ConfirmDialog
          appName={askedApp.name}
          version={asking.version}
          opener={asking.opener}
          onCancel={() => setAsking(null)}
          onConfirm={() => {
            setAsking(null);
            install(asking.id, asking.version, asking.installed);
          }}
        />
      )}
    </div>
  );
}
