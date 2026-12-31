import { create } from 'zustand'
import { invoke } from '@tauri-apps/api/core'
import type { NativePluginCatalog, NativePluginPage } from '../types/plugin'

type NativePluginState = {
  catalog: NativePluginCatalog | null
  pages: NativePluginPage[]
  loading: boolean
  error: string | null
  refresh: () => Promise<void>
}

export const useNativePluginStore = create<NativePluginState>((set) => ({
  catalog: null,
  pages: [],
  loading: false,
  error: null,
  refresh: async () => {
    set({ loading: true, error: null })
    try {
      const catalog = await invoke<NativePluginCatalog>('bundle_manage', { action: 'list', params: {} })
      set({ catalog, pages: catalog.pages ?? [], loading: false })
    } catch (error) {
      set({ loading: false, error: error instanceof Error ? error.message : String(error) })
    }
  },
}))
