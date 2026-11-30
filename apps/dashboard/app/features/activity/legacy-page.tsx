import { Navigate, useLocation, useParams } from 'react-router';

export default function LegacyActivity() {
  const { section } = useParams();
  const { search, hash } = useLocation();
  return <Navigate replace to={`/account${section === 'logs' ? '/logs' : ''}${search}${hash}`} />;
}
