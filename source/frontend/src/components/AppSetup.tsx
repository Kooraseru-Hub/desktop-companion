import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import type { Language } from "@/runtime/client";

export function AppSetup({ language, firstRun, onSave }: {
  language: Language | null;
  firstRun: boolean;
  onSave: (language: Language) => void;
}) {
  const [selected, setSelected] = useState<Language>(language ?? "system");

  return (
    <form className="grid gap-3 p-3" onSubmit={(event) => { event.preventDefault(); onSave(selected); }}>
      <div className="grid gap-1">
        <span>Interface language</span>
        <Select<Language>
          label="Interface language"
          value={selected}
          onChange={setSelected}
          options={[
            { value: "system", label: "System default (English fallback)" },
            { value: "en", label: "English" },
          ]}
        />
      </div>
      <Button type="submit" variant="outline" className="justify-self-start bg-button text-button-text">
        {firstRun ? "Continue" : "Save"}
      </Button>
    </form>
  );
}
