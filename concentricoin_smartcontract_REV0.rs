use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, Transfer};

declare_id!("YourProgramIdHere"); // Replace with your generated program ID after deployment.

const PRECISION: u128 = 1_000_000_000_000; // 10^12 for fixed-point math.

#[program]
pub mod concentric_dividend {
use super::*;

pub fn initialize(ctx: Context<Initialize>, concentric_mint: Pubkey, dividend_mint: Pubkey) -> Result<()> {
let config = &mut ctx.accounts.config;
config.board_authority = ctx.accounts.board.key();
config.concentric_mint = concentric_mint;
config.dividend_mint = dividend_mint;
config.total_staked = 0;
config.reward_per_token = 0;
Ok(())
}

pub fn stake(ctx: Context<Stake>, amount: u64) -> Result<()> {
let config = &mut ctx.accounts.config;
let stake_account = &mut ctx.accounts.stake_account;

// Update rewards before changing stake
update_rewards(stake_account, config.reward_per_token)?;

// Transfer tokens to vault
token::transfer(
CpiContext::new(
ctx.accounts.token_program.to_account_info(),
Transfer {
from: ctx.accounts.user_concentric_account.to_account_info(),
to: ctx.accounts.concentric_vault.to_account_info(),
authority: ctx.accounts.user.to_account_info(),
},
),
amount,
)?;

stake_account.stake_amount += amount;
config.total_staked += amount;

Ok(())
}

pub fn unstake(ctx: Context<Unstake>, amount: u64) -> Result<()> {
let config = &mut ctx.accounts.config;
let stake_account = &mut ctx.accounts.stake_account;

require!(stake_account.stake_amount >= amount, ErrorCode::InsufficientStake);

// Update rewards before changing stake
update_rewards(stake_account, config.reward_per_token)?;

stake_account.stake_amount -= amount;
config.total_staked -= amount;

// Transfer tokens back to user
token::transfer(
CpiContext::new_with_signer(
ctx.accounts.token_program.to_account_info(),
Transfer {
from: ctx.accounts.concentric_vault.to_account_info(),
to: ctx.accounts.user_concentric_account.to_account_info(),
authority: ctx.accounts.concentric_vault.to_account_info(),
},
&[&["vault".as_bytes(), &[ctx.bumps.concentric_vault]]],
),
amount,
)?;

Ok(())
}

pub fn create_proposal(ctx: Context<CreateProposal>, quarter: u32, noi: u64, percentage: u8) -> Result<()> {
require!(ctx.accounts.board.key() == ctx.accounts.config.board_authority, ErrorCode::Unauthorized);

let proposal = &mut ctx.accounts.proposal;
proposal.quarter = quarter;
proposal.noi = noi;
proposal.percentage = percentage;
proposal.yes_votes = 0;
proposal.no_votes = 0;
proposal.start_time = Clock::get()?.unix_timestamp;
proposal.end_time = proposal.start_time + 604800; // 7 days
proposal.approved = false;

Ok(())
}

pub fn vote(ctx: Context<Vote>, is_yes: bool) -> Result<()> {
let config = &ctx.accounts.config;
let proposal = &mut ctx.accounts.proposal;
let vote_record = &mut ctx.accounts.vote_record;
let stake_account = &ctx.accounts.stake_account;

require!(Clock::get()?.unix_timestamp < proposal.end_time, ErrorCode::VotingEnded);
require!(stake_account.stake_amount > 0, ErrorCode::NoStake);

// Update rewards (sync before voting)
update_rewards(&mut ctx.accounts.stake_account, config.reward_per_token)?;

let weight = stake_account.stake_amount;

if vote_record.weight > 0 {
// Revote: subtract old vote
if vote_record.is_yes {
proposal.yes_votes -= vote_record.weight;
} else {
proposal.no_votes -= vote_record.weight;
}
} else {
vote_record.user = ctx.accounts.user.key();
vote_record.proposal = proposal.key();
}

if is_yes {
proposal.yes_votes += weight;
} else {
proposal.no_votes += weight;
}

vote_record.is_yes = is_yes;
vote_record.weight = weight;

Ok(())
}

pub fn finalize_proposal(ctx: Context<FinalizeProposal>) -> Result<()> {
let proposal = &mut ctx.accounts.proposal;
let config = &ctx.accounts.config;

require!(Clock::get()?.unix_timestamp > proposal.end_time, ErrorCode::VotingOngoing);

let total_votes = proposal.yes_votes + proposal.no_votes;
let total_staked = config.total_staked;

if total_votes >= total_staked / 3 && proposal.yes_votes * 3 > total_votes * 2 {
proposal.approved = true;
} else {
proposal.approved = false;
}

Ok(())
}

pub fn deposit_dividend(ctx: Context<DepositDividend>, amount: u64) -> Result<()> {
require!(ctx.accounts.board.key() == ctx.accounts.config.board_authority, ErrorCode::Unauthorized);

// Transfer dividend tokens to vault
token::transfer(
CpiContext::new(
ctx.accounts.token_program.to_account_info(),
Transfer {
from: ctx.accounts.board_dividend_account.to_account_info(),
to: ctx.accounts.dividend_vault.to_account_info(),
authority: ctx.accounts.board.to_account_info(),
},
),
amount,
)?;

let config = &mut ctx.accounts.config;
if config.total_staked > 0 {
config.reward_per_token += (amount as u128 * PRECISION) / config.total_staked as u128;
}

Ok(())
}

pub fn claim_dividend(ctx: Context<ClaimDividend>) -> Result<()> {
let config = &ctx.accounts.config;
let stake_account = &mut ctx.accounts.stake_account;

update_rewards(stake_account, config.reward_per_token)?;

let pending = stake_account.pending_reward;
require!(pending > 0, ErrorCode::NoReward);

stake_account.pending_reward = 0;

// Transfer dividend to user
token::transfer(
CpiContext::new_with_signer(
ctx.accounts.token_program.to_account_info(),
Transfer {
from: ctx.accounts.dividend_vault.to_account_info(),
to: ctx.accounts.user_dividend_account.to_account_info(),
authority: ctx.accounts.dividend_vault.to_account_info(),
},
&[&["dividend_vault".as_bytes(), &[ctx.bumps.dividend_vault]]],
),
pending as u64,
)?;

Ok(())
}

fn update_rewards(stake_account: &mut Account<StakeAccount>, reward_per_token: u128) -> Result<()> {
stake_account.pending_reward += (stake_account.stake_amount as u128 * (reward_per_token - stake_account.reward_per_token)) / PRECISION;
stake_account.reward_per_token = reward_per_token;
Ok(())
}
}

#[derive(Accounts)]
pub struct Initialize<'info> {
#[account(init, payer = user, space = Config::SPACE)]
pub config: Account<'info, Config>,
pub board: Signer<'info>,
pub user: Signer<'info>,
pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Stake<'info> {
#[account(mut)]
pub config: Account<'info, Config>,
#[account(
init_if_needed,
payer = user,
space = StakeAccount::SPACE,
seeds = [b"stake", user.key().as_ref()],
bump
)]
pub stake_account: Account<'info, StakeAccount>,
#[account(mut, token::mint = config.concentric_mint, token::authority = user)]
pub user_concentric_account: Account<'info, TokenAccount>,
#[account(mut, seeds = [b"vault"], bump, token::mint = config.concentric_mint, token::authority = concentric_vault)]
pub concentric_vault: Account<'info, TokenAccount>,
pub user: Signer<'info>,
pub token_program: Program<'info, Token>,
pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Unstake<'info> {
#[account(mut)]
pub config: Account<'info, Config>,
#[account(mut, seeds = [b"stake", user.key().as_ref()], bump)]
pub stake_account: Account<'info, StakeAccount>,
#[account(mut, token::mint = config.concentric_mint, token::authority = user)]
pub user_concentric_account: Account<'info, TokenAccount>,
#[account(mut, seeds = [b"vault"], bump, token::mint = config.concentric_mint, token::authority = concentric_vault)]
pub concentric_vault: Account<'info, TokenAccount>,
pub user: Signer<'info>,
pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct CreateProposal<'info> {
pub config: Account<'info, Config>,
pub board: Signer<'info>,
#[account(init, payer = user, space = Proposal::SPACE)]
pub proposal: Account<'info, Proposal>,
pub user: Signer<'info>,
pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Vote<'info> {
pub config: Account<'info, Config>,
#[account(mut)]
pub proposal: Account<'info, Proposal>,
#[account(mut, seeds = [b"stake", user.key().as_ref()], bump)]
pub stake_account: Account<'info, StakeAccount>,
#[account(
init_if_needed,
payer = user,
space = VoteRecord::SPACE,
seeds = [b"vote", proposal.key().as_ref(), user.key().as_ref()],
bump
)]
pub vote_record: Account<'info, VoteRecord>,
pub user: Signer<'info>,
pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct FinalizeProposal<'info> {
pub config: Account<'info, Config>,
#[account(mut)]
pub proposal: Account<'info, Proposal>,
}

#[derive(Accounts)]
pub struct DepositDividend<'info> {
#[account(mut)]
pub config: Account<'info, Config>,
pub board: Signer<'info>,
#[account(mut, token::mint = config.dividend_mint, token::authority = board)]
pub board_dividend_account: Account<'info, TokenAccount>,
#[account(mut, seeds = [b"dividend_vault"], bump, token::mint = config.dividend_mint, token::authority = dividend_vault)]
pub dividend_vault: Account<'info, TokenAccount>,
pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct ClaimDividend<'info> {
pub config: Account<'info, Config>,
#[account(mut, seeds = [b"stake", user.key().as_ref()], bump)]
pub stake_account: Account<'info, StakeAccount>,
#[account(mut, token::mint = config.dividend_mint, token::authority = user)]
pub user_dividend_account: Account<'info, TokenAccount>,
#[account(mut, seeds = [b"dividend_vault"], bump, token::mint = config.dividend_mint, token::authority = dividend_vault)]
pub dividend_vault: Account<'info, TokenAccount>,
pub user: Signer<'info>,
pub token_program: Program<'info, Token>,
}

#[account]
#[derive(Default)]
pub struct Config {
pub board_authority: Pubkey,
pub concentric_mint: Pubkey,
pub dividend_mint: Pubkey,
pub total_staked: u64,
pub reward_per_token: u128,
}

impl Config {
pub const SPACE: usize = 8 + 32 + 32 + 32 + 8 + 16;
}

#[account]
#[derive(Default)]
pub struct StakeAccount {
pub stake_amount: u64,
pub reward_per_token: u128,
pub pending_reward: u128,
}

impl StakeAccount {
pub const SPACE: usize = 8 + 8 + 16 + 16;
}

#[account]
#[derive(Default)]
pub struct Proposal {
pub quarter: u32,
pub noi: u64,
pub percentage: u8,
pub yes_votes: u64,
pub no_votes: u64,
pub start_time: i64,
pub end_time: i64,
pub approved: bool,
}

impl Proposal {
pub const SPACE: usize = 8 + 4 + 8 + 1 + 8 + 8 + 8 + 8 + 1;
}

#[account]
#[derive(Default)]
pub struct VoteRecord {
pub user: Pubkey,
pub proposal: Pubkey,
pub is_yes: bool,
pub weight: u64,
}

impl VoteRecord {
pub const SPACE: usize = 8 + 32 + 32 + 1 + 8;
}

#[error_code]
pub enum ErrorCode {
#[msg("Unauthorized access")]
Unauthorized,
#[msg("Voting has ended")]
VotingEnded,
#[msg("Voting is still ongoing")]
VotingOngoing,
#[msg("Insufficient stake")]
InsufficientStake,
#[msg("No stake to vote")]
NoStake,
#[msg("No reward to claim")]
NoReward,
}