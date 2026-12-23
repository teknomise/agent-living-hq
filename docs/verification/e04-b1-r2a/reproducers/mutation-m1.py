p='src/session_state.rs'; s=open(p).read()
old='''    pub fn is_ended(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)'''
assert s.count(old)==1
s=s.replace(old,'''    pub fn is_ended(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled | Self::CancelUnverified)''')
open(p,'w').write(s)
