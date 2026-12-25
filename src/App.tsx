import AppRow from "@/components/AppRow";
import Footer from "@/components/Footer";
import { tauriBackend, type Backend } from "@/lib/backend";
import { useLauncher } from "@/lib/useLauncher";

export default function App({ backend = tauriBackend }: { backend?: Backend }) {
  const { state, picks, receivedAt, pick } = useLauncher(backend);
  const busy = state?.apps.some((app) => app.job !== null) ?? false;

  return (
    <>
      <main>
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
              onInstall={(version) => {
                // 入れている間、欄にはこの版を出し続ける。Rust が断ると選んだままになるが、
                // 欄とボタンは同じ版を指すので、押し直せるだけで困らない
                pick(app.id, version);
                backend.installVersion(app.id, version).catch(console.error);
              }}
              onOpen={() => void backend.openApp(app.id).catch(console.error)}
            />
          ))}
        </ul>
      </main>
      {state && (
        <Footer
          version={state.version}
          checkedAt={state.checkedAt}
          checking={state.checking}
          now={receivedAt}
          onCheck={() => void backend.checkNow().catch(console.error)}
        />
      )}
    </>
  );
}
