import { useId, useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import type { CharacterIdentity, ManagementClient, ModelProvider } from "@/runtime/client";

export function CharacterSetup({ character, initialModel, providers, pickAsset, onSave, onRemove }: {
  character?: CharacterIdentity;
  initialModel?: string;
  providers: ModelProvider[];
  pickAsset?: ManagementClient["pickAsset"];
  onSave: (draft: CharacterIdentity) => void;
  onRemove: () => void;
}) {
  const [name, setName] = useState(character?.name ?? "");
  const [model, setModel] = useState(character?.model ?? initialModel ?? "");
  const [providerId, setProviderId] = useState(character?.provider ?? providers[0]?.id ?? "");
  const [confirmRemoval, setConfirmRemoval] = useState(false);
  const [error, setError] = useState("");
  const modelInput = useId();

  function selectModel(path: string, provider: ModelProvider) {
    if (!provider.extensions.some((extension) => path.toLowerCase().endsWith(`.${extension.toLowerCase()}`))) {
      setError(`${provider.name} accepts ${provider.extensions.map((extension) => `.${extension}`).join(", ")} files.`);
      return;
    }
    setModel(path);
    setProviderId(provider.id);
    setError("");
  }

  async function browse(provider: ModelProvider) {
    if (!pickAsset) return;
    try {
      const path = await pickAsset(provider, `Import ${provider.name} model`);
      if (path) selectModel(path, provider);
    } catch (error) {
      setError(String(error));
    }
  }

  function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (name.trim() && model && providerId) onSave({ name: name.trim(), model, provider: providerId });
  }

  return (
    <form className="grid gap-3 p-3" onSubmit={save}>
      <label className="grid gap-1">
        <span>Name</span>
        <input
          type="text"
          autoFocus
          required
          maxLength={100}
          value={name}
          onChange={(event) => setName(event.currentTarget.value)}
          className="min-w-0 rounded-sm border border-border bg-background px-2 py-1.5 focus-visible:outline-2 focus-visible:outline-ring"
        />
      </label>
      <section aria-label="Model providers" className="grid gap-1">
        <h2 className="font-semibold">Character model</h2>
        {model && <p className="wrap-anywhere text-xs text-muted-foreground" title={model}>{model.split(/[/\\]/).at(-1)}</p>}
        {providers.length === 0 && <p className="text-muted-foreground">No model providers are enabled.</p>}
        {providers.map((provider, index) => (
          <details key={provider.id} open={providers.length === 1} className="rounded-sm border border-border p-2">
            <summary className="cursor-pointer">
              {provider.name} <span className="text-xs text-muted-foreground">{provider.extensions.map((extension) => `.${extension}`).join(", ")}</span>
            </summary>
            <div className="mt-2">
              {pickAsset ? (
                <Button type="button" variant="outline" onClick={() => void browse(provider)}>Import {provider.name}…</Button>
              ) : (
                <>
                  <label htmlFor={`${modelInput}-${index}`} className="sr-only">Character model</label>
                  <input
                    id={`${modelInput}-${index}`}
                    type="file"
                    accept={provider.extensions.map((extension) => `.${extension}`).join(",")}
                    onChange={(event) => {
                      const file = event.currentTarget.files?.[0];
                      if (file) selectModel(file.name, provider);
                    }}
                    className="max-w-full text-xs file:me-2 file:rounded-sm file:border file:border-border file:bg-button file:px-2 file:py-1.5 file:text-button-text"
                  />
                </>
              )}
            </div>
          </details>
        ))}
      </section>
      {error && <p role="alert" className="text-xs">{error}</p>}
      {confirmRemoval ? (
        <div role="group" aria-label="Confirm removal" className="grid gap-2 border-t border-border pt-3">
          <p className="wrap-anywhere">Remove {character?.name}?</p>
          <div className="flex flex-wrap gap-2">
            <Button type="button" variant="outline" onClick={onRemove}>Remove</Button>
            <Button type="button" variant="ghost" onClick={() => setConfirmRemoval(false)}>Cancel</Button>
          </div>
        </div>
      ) : (
        <div className="flex flex-wrap gap-2">
          <Button type="submit" variant="outline" className="bg-button text-button-text" disabled={!name.trim() || !model || !providerId}>
            {character ? "Save Changes" : "Add Character"}
          </Button>
          {character && <Button type="button" variant="ghost" onClick={() => setConfirmRemoval(true)}>Remove Character</Button>}
        </div>
      )}
    </form>
  );
}
