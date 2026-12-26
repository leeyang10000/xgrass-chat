import React, { createContext, useContext } from 'react';
import { AppServices } from './services';
import { useStore } from '../core/store';

const ServicesContext = createContext<AppServices | null>(null);

export function ServicesProvider({
  services,
  children,
}: {
  services: AppServices;
  children: React.ReactNode;
}) {
  return (
    <ServicesContext.Provider value={services}>{children}</ServicesContext.Provider>
  );
}

export function useServices(): AppServices {
  const ctx = useContext(ServicesContext);
  if (!ctx) throw new Error('useServices must be used inside ServicesProvider');
  return ctx;
}

export function useCurrentSession() {
  const services = useServices();
  return useStore(services.session);
}

export function useAccountState() {
  const services = useServices();
  return useStore(services.connection.account);
}

export function useConnectionUi() {
  const services = useServices();
  return useStore(services.connection.connection);
}

export function useChatState() {
  const services = useServices();
  return useStore(services.chat.store);
}
