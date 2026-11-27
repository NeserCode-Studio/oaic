import { useEffect, useMemo, useState } from "react";

import { getProviderDescriptors } from "@/lib/music-api";
import type {
  MusicSource,
  ProviderCapability,
  ProviderDescriptor,
} from "@/shared/music";

export function useProviderCapabilities() {
  const [descriptors, setDescriptors] = useState<ProviderDescriptor[] | null>(
    null
  );

  useEffect(() => {
    let active = true;
    void getProviderDescriptors()
      .then((value) => {
        if (active) setDescriptors(value);
      })
      .catch(() => {
        if (active) setDescriptors([]);
      });
    return () => {
      active = false;
    };
  }, []);

  return useMemo(
    () => ({
      descriptors,
      supports: (source: MusicSource, capability: ProviderCapability) =>
        descriptors?.some(
          (descriptor) =>
            descriptor.source === source &&
            descriptor.capabilities.operations.includes(capability)
        ) ?? false,
      supportsAny: (capability: ProviderCapability) =>
        descriptors?.some((descriptor) =>
          descriptor.capabilities.operations.includes(capability)
        ) ?? false,
    }),
    [descriptors]
  );
}
