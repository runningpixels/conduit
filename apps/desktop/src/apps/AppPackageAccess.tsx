/// What a shared app can ask for, with the reasons it gives: the same list on
/// the sender's Share dialog and the receiver's Add screen.

import { useT } from '../i18n';
import type { AppPackageAbility, AppPackageSite } from '../ipc/contracts';
import { useSiteLabel } from '../workspace/ArtifactNetwork';

export function AppPackageAccess({
  sites,
  abilities,
}: {
  sites: readonly AppPackageSite[];
  abilities: readonly AppPackageAbility[];
}) {
  const t = useT();
  const siteLabel = useSiteLabel();
  if (sites.length === 0 && abilities.length === 0) {
    return <p className="app-details-asks">{t('apps.package.asksNothing')}</p>;
  }
  return (
    <ul className="app-package-access">
      {sites.map((site) => (
        <li key={site.origin}>
          <span>{t('apps.package.contact', { host: siteLabel(site.origin) })}</span>
          {site.reason && <q>{site.reason}</q>}
        </li>
      ))}
      {abilities.map((ability) => (
        <li key={ability.name}>
          <span>{t(`apps.package.ability.${ability.name}`)}</span>
          {ability.reason && <q>{ability.reason}</q>}
        </li>
      ))}
    </ul>
  );
}
